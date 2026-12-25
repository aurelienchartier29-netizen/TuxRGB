//! The captures the effects feed on: sound, screen, sensors, shaders and what
//! the players play. Each runs only while an effect or a display needs it.

use super::{CaptureRequest, CaptureStatus, ServiceEvent, until};
use crate::media::MediaWatch;
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::mpsc;
use tokio::task::{JoinError, JoinHandle, spawn_blocking};
use tuxrgb_capture::CaptureError;
use tuxrgb_capture::audio::AudioCapture;
use tuxrgb_capture::hardware::{self, HardwareMonitor};
use tuxrgb_capture::screen::ScreenCapture;
use tuxrgb_capture::shader::{ShaderRenderer, ShaderSettings};
use tuxrgb_core::SharedInputs;

/// A capture that is wanted must run: how often a running one is looked at
/// (it can end by itself: sound server restarted, sharing stopped).
const CAPTURE_CHECK: Duration = Duration::from_secs(1);
/// After a resume, the screens and the sound come back first.
const CAPTURE_AFTER_RESUME: Duration = Duration::from_secs(3);

/// Whether the screen may be shared (again). Once refused in the desktop's
/// picker, or stopped from the desktop, only choosing the effect again asks
/// for it anew: every page shown sends a request, and the picker came back
/// each time (up to 4.7.0). A sleep, or screens that go off (some are then
/// unplugged as far as the desktop knows), can end a sharing too: that one
/// comes back by itself.
#[derive(Debug, Default)]
struct Sharing {
    refused: bool,
    stopped_at: Option<tokio::time::Instant>,
    disturbed_at: Option<tokio::time::Instant>,
}

impl Sharing {
    /// A sharing that ends this close to a sleep or to screens going off or
    /// on was not stopped by the user (the time asleep does not count).
    const CLOSE: Duration = Duration::from_secs(15);

    fn allowed(&self) -> bool {
        !self.refused
    }

    /// The effect was chosen (again).
    fn chosen(&mut self) {
        self.refused = false;
        self.stopped_at = None;
    }

    /// The user closed the picker.
    fn refused(&mut self) {
        self.refused = true;
        self.stopped_at = None;
    }

    /// The desktop ended the sharing. `true`: to be started again.
    fn ended(&mut self, now: tokio::time::Instant) -> bool {
        let disturbed = self
            .disturbed_at
            .is_some_and(|t| now.saturating_duration_since(t) < Self::CLOSE);
        if !disturbed {
            self.refused = true;
            self.stopped_at = Some(now);
        }
        disturbed
    }

    /// The system wakes up, or the screens go off or on.
    fn disturbed(&mut self, now: tokio::time::Instant) {
        self.disturbed_at = Some(now);
        if self
            .stopped_at
            .take()
            .is_some_and(|t| now.saturating_duration_since(t) < Self::CLOSE)
        {
            self.refused = false;
        }
    }
}

/// When a capture that ended by itself, or could not start, is tried again:
/// after 2 seconds, then less and less often.
#[derive(Debug, Default)]
struct Retry {
    tries: u32,
    at: Option<tokio::time::Instant>,
    running_since: Option<tokio::time::Instant>,
}

impl Retry {
    const LONGEST: Duration = Duration::from_secs(60);

    fn running(&mut self) {
        self.at = None;
        self.running_since = Some(tokio::time::Instant::now());
    }

    fn again(&mut self) {
        // It worked for a good while: a new trouble, not the same one.
        if self
            .running_since
            .take()
            .is_some_and(|t| t.elapsed() > Self::LONGEST)
        {
            self.tries = 0;
        }
        let wait = Duration::from_secs(2 << self.tries.min(5)).min(Self::LONGEST);
        self.tries += 1;
        self.at = Some(tokio::time::Instant::now() + wait);
    }

    fn due(&self) -> bool {
        self.at.is_some_and(|t| t <= tokio::time::Instant::now())
    }
}

/// A started capture of the screen, and the permission to start it again.
type ScreenStart = Result<(ScreenCapture, Option<String>), CaptureError>;

pub(super) struct Captures {
    inputs: SharedInputs,
    ev: mpsc::UnboundedSender<ServiceEvent>,
    /// The latest request.
    wanted: CaptureRequest,
    audio: Option<AudioCapture>,
    audio_retry: Retry,
    screen: Option<ScreenCapture>,
    screen_retry: Retry,
    /// The portal may be showing its picker: the start runs on its own, so
    /// sound, sensors and shaders keep following the requests meanwhile.
    screen_starting: Option<JoinHandle<ScreenStart>>,
    sharing: Sharing,
    /// Newest permission to share the screen: never the picker by surprise.
    token: Option<String>,
    sensors: Option<(HardwareMonitor, Duration)>,
    shader: Option<(ShaderRenderer, ShaderSettings)>,
    players: Option<MediaWatch>,
}

/// Ends a capture, which waits for its thread, without holding anything else.
async fn end<T: Send + 'static>(capture: T) {
    let _ = spawn_blocking(move || drop(capture)).await;
}

impl Captures {
    pub fn new(inputs: SharedInputs, ev: mpsc::UnboundedSender<ServiceEvent>) -> Self {
        Self {
            inputs,
            ev,
            wanted: CaptureRequest::default(),
            audio: None,
            audio_retry: Retry::default(),
            screen: None,
            screen_retry: Retry::default(),
            screen_starting: None,
            sharing: Sharing::default(),
            token: None,
            sensors: None,
            shader: None,
            players: None,
        }
    }

    fn say(&self, event: ServiceEvent) {
        let _ = self.ev.send(event);
    }

    /// `disturbed`: the computer woke up, or its screens went off or on.
    pub async fn run(
        mut self,
        mut requests: mpsc::UnboundedReceiver<CaptureRequest>,
        disturbed: Arc<tokio::sync::Notify>,
    ) {
        loop {
            let (audio, screen) = (self.audio_retry.at, self.screen_retry.at);
            let next_try = audio.into_iter().chain(screen).min();
            let running = self.audio.is_some() || self.screen.is_some();
            let asked = tokio::select! {
                request = requests.recv() => {
                    let Some(mut request) = request else { break };
                    // Only the latest request matters (effects switched
                    // quickly): no start / stop of what is already obsolete.
                    while let Ok(newer) = requests.try_recv() {
                        let chosen = request.chosen;
                        request = newer;
                        request.chosen |= chosen;
                    }
                    self.asked(request);
                    true
                }
                () = tokio::time::sleep(CAPTURE_CHECK), if running => {
                    self.check().await;
                    continue;
                }
                () = disturbed.notified() => {
                    self.disturbed();
                    continue;
                }
                started = async {
                    match self.screen_starting.as_mut() {
                        Some(task) => task.await,
                        None => std::future::pending().await,
                    }
                } => {
                    self.screen_starting = None;
                    self.screen_started(started).await;
                    continue;
                }
                // One that failed is tried again.
                () = until(next_try) => false,
            };
            self.follow_sensors().await;
            self.follow_shader().await;
            self.follow_players();
            self.follow_audio(asked).await;
            self.follow_screen(asked).await;
        }
        if let Some(task) = self.screen_starting.take() {
            task.abort();
        }
        if let Some(m) = self.players.take() {
            m.stop();
        }
    }

    fn asked(&mut self, request: CaptureRequest) {
        if request.screen_effect && (request.chosen || !self.wanted.screen_effect) {
            self.sharing.chosen();
        }
        if request.screencast_token.is_some() {
            self.token.clone_from(&request.screencast_token);
        }
        self.wanted = request;
    }

    /// The screen can be shared again without the desktop's picker.
    fn silent(&self) -> bool {
        self.token.is_some() || cfg!(windows)
    }

    /// Captures that ended by themselves.
    async fn check(&mut self) {
        if self.audio.as_ref().is_some_and(AudioCapture::ended)
            && let Some(audio) = self.audio.take()
        {
            tracing::warn!("audio capture lost: started again shortly");
            end(audio).await;
            self.inputs.set_audio(None);
            self.audio_retry.again();
            self.say(ServiceEvent::Audio(CaptureStatus::Starting));
        }
        if let Some(server_gone) = self.screen.as_ref().and_then(ScreenCapture::ended)
            && let Some(screen) = self.screen.take()
        {
            tracing::warn!(server_gone, "screen capture lost");
            screen.stop().await;
            self.inputs.set_screen(None);
            let back = server_gone || self.sharing.ended(tokio::time::Instant::now());
            let status = if back && self.silent() {
                self.screen_retry.again();
                CaptureStatus::Starting
            } else {
                // From the desktop (« stop sharing »): respected.
                let said = crate::i18n::t("le partage de l'écran s'est arrêté");
                CaptureStatus::Failed(said.to_owned())
            };
            self.say(ServiceEvent::Screen(status));
        }
    }

    /// A sleep can take the screens away, and the sharing with them: whatever
    /// is wanted runs again.
    fn disturbed(&mut self) {
        let now = tokio::time::Instant::now();
        let soon = now + CAPTURE_AFTER_RESUME;
        self.sharing.disturbed(now);
        if self.wanted.audio && self.audio.is_none() {
            self.audio_retry.at = Some(soon);
        }
        if self.wanted.screen
            && self.screen.is_none()
            && self.screen_starting.is_none()
            && self.sharing.allowed()
            && self.silent()
        {
            self.screen_retry.at = Some(soon);
        }
    }

    async fn screen_started(&mut self, started: Result<ScreenStart, JoinError>) {
        let status = match started {
            Ok(Ok((screen, token))) => {
                if token.is_some() {
                    self.token.clone_from(&token);
                }
                self.say(ServiceEvent::ScreencastToken(token));
                if self.wanted.screen {
                    self.screen_retry.running();
                    self.screen = Some(screen);
                    CaptureStatus::Running
                } else {
                    // No longer wanted while the picker was open.
                    screen.stop().await;
                    self.inputs.set_screen(None);
                    CaptureStatus::Off
                }
            }
            // Started again after a loss (the desktop's portal comes back
            // after PipeWire): a few more tries.
            Ok(Err(e))
                if self.wanted.screen
                    && (1..6).contains(&self.screen_retry.tries)
                    && !matches!(e, CaptureError::Cancelled) =>
            {
                tracing::info!("screen capture: {e}");
                self.screen_retry.again();
                return;
            }
            Ok(Err(CaptureError::Cancelled)) => {
                self.screen_retry = Retry::default();
                self.sharing.refused();
                CaptureStatus::Cancelled
            }
            Ok(Err(e)) => {
                tracing::warn!("screen capture unavailable: {e}");
                self.screen_retry = Retry::default();
                CaptureStatus::Failed(e.to_string())
            }
            Err(e) => {
                self.screen_retry = Retry::default();
                CaptureStatus::Failed(e.to_string())
            }
        };
        self.say(ServiceEvent::Screen(status));
    }

    /// The sensors (cheap, no permission), started again when a display
    /// wants them read more or less often.
    async fn follow_sensors(&mut self) {
        let wanted = self.wanted.hardware;
        let period = self
            .wanted
            .hardware_period
            .unwrap_or(hardware::PERIOD)
            .max(hardware::MIN_PERIOD);
        if let Some((sensors, _)) = self.sensors.take_if(|(_, p)| !wanted || *p != period) {
            end(sensors).await;
        }
        if wanted && self.sensors.is_none() {
            match HardwareMonitor::start(self.inputs.clone(), period) {
                Ok(sensors) => self.sensors = Some((sensors, period)),
                Err(e) => tracing::warn!("hardware sensors: {e}"),
            }
        }
    }

    /// The GLSL shader, on the GPU.
    async fn follow_shader(&mut self) {
        let status = match (self.wanted.shader.clone(), self.shader.take()) {
            (Some(want), None) => {
                self.say(ServiceEvent::Shader(CaptureStatus::Starting));
                let (inputs, settings) = (self.inputs.clone(), want.clone());
                match spawn_blocking(move || ShaderRenderer::start(inputs, settings)).await {
                    Ok(Ok(shader)) => {
                        self.shader = Some((shader, want));
                        CaptureStatus::Running
                    }
                    Ok(Err(e)) => CaptureStatus::Failed(e.to_string()),
                    Err(e) => CaptureStatus::Failed(e.to_string()),
                }
            }
            (Some(want), Some((shader, current))) => {
                let (now, status) = if want == current {
                    (current, None)
                } else {
                    match shader.update(want.clone()) {
                        Ok(()) => (want, Some(CaptureStatus::Running)),
                        Err(e) => (current, Some(CaptureStatus::Failed(e))),
                    }
                };
                self.shader = Some((shader, now));
                let Some(status) = status else { return };
                status
            }
            (None, Some((shader, _))) => {
                end(shader).await;
                CaptureStatus::Off
            }
            (None, None) => return,
        };
        self.say(ServiceEvent::Shader(status));
    }

    /// The players and their covers.
    fn follow_players(&mut self) {
        let online = self.wanted.media_online;
        if !self.wanted.media {
            if let Some(players) = self.players.take() {
                players.stop();
            }
        } else if let Some(players) = &self.players {
            if players.online() != online {
                players.set_online(online);
            }
        } else {
            let ev = self.ev.clone();
            let playing = Arc::new(move |now| {
                let _ = ev.send(ServiceEvent::Media(now));
            });
            self.players = Some(MediaWatch::start(self.inputs.clone(), online, playing));
        }
    }

    async fn follow_audio(&mut self, asked: bool) {
        if !self.wanted.audio {
            self.audio_retry = Retry::default();
            if let Some(audio) = self.audio.take() {
                end(audio).await;
                self.inputs.set_audio(None);
                self.say(ServiceEvent::Audio(CaptureStatus::Off));
            }
            return;
        }
        if self.audio.is_some() || !(asked || self.audio_retry.due()) {
            return;
        }
        if asked {
            self.say(ServiceEvent::Audio(CaptureStatus::Starting));
        }
        let inputs = self.inputs.clone();
        let (never, error) = match spawn_blocking(move || AudioCapture::start(inputs)).await {
            Ok(Ok(audio)) => {
                self.audio = Some(audio);
                self.audio_retry.running();
                self.say(ServiceEvent::Audio(CaptureStatus::Running));
                return;
            }
            Ok(Err(e)) => (matches!(e, CaptureError::NoPipeWire), e.to_string()),
            Err(e) => (false, e.to_string()),
        };
        // Said the first time only: it is tried again until the sound server
        // is there (a session that starts, a restart), unless this system has
        // none.
        let first = asked || self.audio_retry.tries <= 1;
        if never {
            self.audio_retry = Retry::default();
        } else {
            self.audio_retry.again();
        }
        if first {
            tracing::warn!("audio capture unavailable: {error}");
            self.say(ServiceEvent::Audio(CaptureStatus::Failed(error)));
        }
    }

    async fn follow_screen(&mut self, asked: bool) {
        if !self.wanted.screen {
            self.screen_retry = Retry::default();
            // (One that still waits for the picker is stopped as soon as it
            // has started, see `screen_started`.)
            if let Some(screen) = self.screen.take() {
                screen.stop().await;
                self.inputs.set_screen(None);
                self.say(ServiceEvent::Screen(CaptureStatus::Off));
            }
            return;
        }
        let there = self.screen.is_some() || self.screen_starting.is_some();
        let now = (asked && self.sharing.allowed()) || self.screen_retry.due();
        if there || !now {
            return;
        }
        self.screen_retry.at = None;
        self.say(ServiceEvent::Screen(CaptureStatus::Starting));
        let token = if asked {
            self.wanted.screencast_token.clone()
        } else {
            self.token.clone()
        };
        let start = ScreenCapture::start(self.inputs.clone(), token);
        self.screen_starting = Some(tokio::spawn(start));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refused_sharing_waits_for_the_effect_to_be_chosen_again() {
        let start = tokio::time::Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let mut s = Sharing::default();
        assert!(s.allowed());
        // Refused in the picker: other pages, a sleep, nothing asks again.
        s.refused();
        s.disturbed(at(1));
        assert!(!s.allowed());
        s.chosen();
        assert!(s.allowed());
        // Stopped from the desktop, long after a wake-up.
        assert!(!s.ended(at(100)));
        assert!(!s.allowed());
        // A sleep an hour later changes nothing.
        s.disturbed(at(3700));
        assert!(!s.allowed());
        s.chosen();
        // Ended just after the wake-up: not by the user.
        s.disturbed(at(4000));
        assert!(s.ended(at(4005)));
        assert!(s.allowed());
        // Ended while falling asleep (this clock stops then): neither.
        assert!(!s.ended(at(5000)));
        assert!(!s.allowed());
        s.disturbed(at(5004));
        assert!(s.allowed());
    }

    #[test]
    fn a_lost_capture_is_tried_again_less_and_less_often() {
        use tokio::time::Instant;
        let wait = |r: &Retry| {
            r.at.expect("planned")
                .duration_since(Instant::now())
                .as_secs_f32()
                .round() as u64
        };
        let ago = |s| Instant::now().checked_sub(Duration::from_secs(s));
        let mut r = Retry::default();
        assert!(!r.due(), "nothing planned");
        let waits: Vec<u64> = (0..8)
            .map(|_| {
                r.again();
                wait(&r)
            })
            .collect();
        assert_eq!(waits, [2, 4, 8, 16, 32, 60, 60, 60]);
        assert!(!r.due());
        r.at = Some(Instant::now());
        assert!(r.due());
        r.running();
        assert!(!r.due());
        // It ran for a moment only: the same trouble goes on.
        if let Some(t) = ago(5) {
            r.running_since = Some(t);
            r.again();
            assert_eq!(wait(&r), 60);
        }
        // For a good while: a new one.
        if let Some(t) = ago(300) {
            r.running_since = Some(t);
            r.again();
            assert_eq!(wait(&r), 2);
        }
    }
}
