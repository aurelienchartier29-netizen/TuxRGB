//! Windows: the media sessions of the system (the ones the volume overlay
//! and the lock screen show: Spotify, browsers for YouTube, the Media
//! Player…).
//!
//! They are read every second on a thread of their own; the thumbnail when
//! what plays changes, and once more a moment later (browsers often give
//! the picture after the title).

use super::{CoverStatus, Decoded, MAX_BYTES, Shared, Track, one_line, picture_id};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::{DataReader, IRandomAccessStreamReference};
use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};

const POLL: Duration = Duration::from_secs(1);
/// Looks at the thumbnail after the one a new title gets: this long after
/// each other, then at the pace of the last (a picture can come late, or
/// change while the title stays).
const LOOKS: [Duration; 3] = [
    Duration::from_secs(2),
    Duration::from_secs(5),
    Duration::from_secs(20),
];

/// Until `stop` is set. Windows may answer late: whoever stops this never
/// waits for it (see [`Shared::close`]).
pub(super) fn run(shared: &Shared, stop: &AtomicBool) {
    // SAFETY: WinRT on this thread, which ends with this function.
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    // (Windows 10 1809 or later; older: the effect keeps the desktop's
    // colours.)
    match Manager::RequestAsync().and_then(|op| op.get()) {
        Ok(manager) => watch(&manager, shared, stop),
        Err(e) => tracing::warn!("media sessions: {e}"),
    }
    if com.is_ok() {
        // SAFETY: once for the call above; nothing of WinRT is left.
        unsafe { CoUninitialize() };
    }
}

/// What was published: again only when it changes.
#[derive(PartialEq)]
struct Shown {
    key: String,
    playing: bool,
    picture: Option<u64>,
    /// The picture, or a second look that found none.
    settled: bool,
}

fn watch(manager: &Manager, shared: &Shared, stop: &AtomicBool) {
    let mut shown: Option<Shown> = None;
    let mut picture: Option<(u64, Result<Arc<Decoded>, CoverStatus>)> = None;
    // Looks at the thumbnail of this title, and when the next one is due.
    let (mut looks, mut next_look) = (0, Instant::now());
    let mut gone: Option<Instant> = None;
    while !stop.load(Ordering::Relaxed) {
        let now = Instant::now();
        if let Some((track, key, thumbnail)) = current(manager) {
            gone = None;
            if shown.as_ref().is_none_or(|s| s.key != key) {
                (looks, next_look) = (0, now);
            }
            if now >= next_look {
                match thumbnail.and_then(|t| read(&t).ok()) {
                    Some(bytes) => {
                        let id = picture_id(&bytes);
                        if picture.as_ref().is_none_or(|(known, _)| *known != id) {
                            picture = Some((id, decoded(shared, id, &bytes)));
                        }
                    }
                    None if looks == 0 => picture = None,
                    // (A later look that finds nothing keeps the picture.)
                    None => {}
                }
                next_look = now + LOOKS[looks.min(LOOKS.len() - 1)];
                looks += 1;
            }
            let this = Shown {
                key,
                playing: track.playing,
                picture: picture.as_ref().map(|(id, _)| *id),
                settled: picture.is_some() || looks > 1,
            };
            if shown.as_ref() != Some(&this) {
                let cover = match &picture {
                    Some((_, Ok(d))) => Ok(d),
                    Some((_, Err(why))) => Err(why.clone()),
                    None if this.settled => Err(CoverStatus::Missing),
                    None => Err(CoverStatus::Loading),
                };
                shared.publish(Some(&track), cover);
                shown = Some(this);
            }
        } else if shown.is_some() {
            // Nothing is open any more: the cover stays a moment.
            let at = *gone.get_or_insert(now + shared.grace);
            if now >= at {
                shared.publish(None, Err(CoverStatus::Missing));
                (shown, picture, gone) = (None, None, None);
            }
        }
        // Stops within a tenth of a second.
        while now.elapsed() < POLL && !stop.load(Ordering::Relaxed) {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// The session to follow: the one the system shows, unless it is paused
/// while another one plays.
fn session(manager: &Manager) -> Option<Session> {
    let current = manager.GetCurrentSession().ok();
    if current.as_ref().is_some_and(playing) {
        return current;
    }
    manager
        .GetSessions()
        .ok()
        .and_then(|all| all.into_iter().find(playing))
        .or(current)
}

fn playing(session: &Session) -> bool {
    session
        .GetPlaybackInfo()
        .and_then(|info| info.PlaybackStatus())
        .is_ok_and(|status| status == Status::Playing)
}

/// What is playing, a key that changes with the player and the title, and
/// the thumbnail.
fn current(manager: &Manager) -> Option<(Track, String, Option<IRandomAccessStreamReference>)> {
    let session = session(manager)?;
    let app = session.SourceAppUserModelId().ok()?.to_string();
    let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
    let title = one_line(&props.Title().ok()?.to_string());
    let artist = one_line(&props.Artist().map(|s| s.to_string()).unwrap_or_default());
    if title.is_empty() && artist.is_empty() {
        return None;
    }
    let key = format!("{app}\n{title}\n{artist}");
    let track = Track {
        player: player_name(&app),
        title,
        artist,
        playing: playing(&session),
        // The picture comes from the system, not from an address.
        art: None,
    };
    Some((track, key, props.Thumbnail().ok()))
}

/// "Spotify.exe", "MSEdge", "308046B0AF4A39CB" (Firefox) → a name.
fn player_name(app: &str) -> String {
    let lower = app.to_ascii_lowercase();
    let known = [
        ("spotify", "Spotify"),
        ("msedge", "Microsoft Edge"),
        ("chrome", "Google Chrome"),
        ("firefox", "Firefox"),
        ("308046b0af4a39cb", "Firefox"),
        ("brave", "Brave"),
        ("opera", "Opera"),
        ("vivaldi", "Vivaldi"),
        ("vlc", "VLC"),
        ("zunemusic", "Lecteur multimédia"),
        ("zunevideo", "Films et TV"),
        ("deezer", "Deezer"),
        ("tidal", "TIDAL"),
        ("applemusic", "Apple Music"),
        ("itunes", "iTunes"),
    ];
    for (needle, name) in known {
        if lower.contains(needle) {
            return crate::i18n::t(name).to_owned();
        }
    }
    let base = app.split(['!', '_']).next().unwrap_or(app);
    one_line(base.trim_end_matches(".exe").trim_end_matches(".EXE"))
}

/// The thumbnail's bytes, at most [`MAX_BYTES`].
fn read(thumbnail: &IRandomAccessStreamReference) -> windows::core::Result<Vec<u8>> {
    let stream = thumbnail.OpenReadAsync()?.get()?;
    let size = stream.Size()?;
    if size == 0 || size > MAX_BYTES {
        return Err(windows::core::Error::from(
            windows::Win32::Foundation::E_FAIL,
        ));
    }
    let reader = DataReader::CreateDataReader(&stream)?;
    let loaded = reader.LoadAsync(size as u32)?.get()?;
    let mut bytes = vec![0u8; loaded.min(size as u32) as usize];
    reader.ReadBytes(&mut bytes)?;
    Ok(bytes)
}

/// The picture, from the cache when it was seen lately.
fn decoded(shared: &Shared, id: u64, bytes: &[u8]) -> Result<Arc<Decoded>, CoverStatus> {
    if let Some(d) = shared.cached(id) {
        return Ok(d);
    }
    match super::decode(id, bytes) {
        Ok(d) => {
            let d = Arc::new(d);
            shared.remember(d.clone());
            Ok(d)
        }
        Err(why) => {
            tracing::info!("media sessions: cover not shown ({why})");
            Err(CoverStatus::Failed(why))
        }
    }
}
