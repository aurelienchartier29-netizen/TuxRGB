//! Linux: the MPRIS players of the session bus (`org.mpris.MediaPlayer2.*`).
//!
//! Players are listed once, then followed through the bus's signals –
//! players coming and leaving, their properties changing – with a slow
//! check now and then in case a player forgets to say something.
//!
//! The loop never waits for a player nor for a picture: questions (with a
//! deadline) and pictures are tasks of their own, whose answers come back to
//! it. A frozen player stays silent, nothing else.

use super::{CoverStatus, Decoded, Origin, Shared, Track, one_line};
use futures::StreamExt;
use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;
use tokio::task::JoinSet;
use tokio::time::Instant;
use zbus::zvariant::{OwnedValue, Value};

const NAMESPACE: &str = "org.mpris.MediaPlayer2";
const PREFIX: &str = "org.mpris.MediaPlayer2.";
const PATH: &str = "/org/mpris/MediaPlayer2";
const PLAYER: &str = "org.mpris.MediaPlayer2.Player";
/// Repeats what the other players play: nothing of its own.
const PROXY: &str = "org.mpris.MediaPlayer2.playerctld";
/// Longest wait for a player's answer.
const CALL: Duration = Duration::from_secs(2);
/// Every player is asked again this often.
const REFRESH: Duration = Duration::from_secs(20);
/// A picture in a file is looked at again this long after a new title: some
/// players say the title first and write the picture next.
const SETTLE: Duration = Duration::from_millis(2500);
/// A new title without a picture is given that long to get one before the
/// desktop's colours take over from the previous picture: browsers say the
/// title, then fetch the picture.
const LATE: Duration = Duration::from_millis(2500);
/// A picture that could not be read is tried again after these delays.
const RETRIES: [Duration; 2] = [Duration::from_secs(3), Duration::from_secs(12)];

pub(super) async fn run(shared: Arc<Shared>) {
    loop {
        let result = match zbus::Connection::session().await {
            Ok(conn) => watch(&conn, &shared).await,
            Err(e) => Err(e),
        };
        if let Err(e) = result {
            tracing::warn!("media players: {e}");
        }
        // Session bus lost (rare): nothing plays as far as we know; try
        // again in a moment.
        shared.publish(None, Err(CoverStatus::Missing));
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
}

/// A player, known by its unique bus name.
struct Player {
    track: Track,
    origin: Origin,
    /// When it last started playing or changed track ([`State::clock`]).
    active: u64,
}

/// What a player answered.
struct Answer {
    /// Its well-known name (`org.mpris.MediaPlayer2.spotify`).
    name: String,
    unique: String,
    props: HashMap<String, OwnedValue>,
    /// Asked the first time only: its own name ("Spotify"), its process.
    about: Option<(Option<String>, Option<u32>)>,
    /// [`State::clock`] when it was asked.
    asked: u64,
    /// Asked for the second time in a row.
    again: bool,
}

#[derive(Default)]
struct State {
    /// The players' names on the bus, and who owns them once known.
    names: HashMap<String, Option<String>>,
    players: HashMap<String, Player>,
    /// Counts events.
    clock: u64,
    /// When each player last said something by itself.
    heard: HashMap<String, u64>,
}

impl State {
    fn tick(&mut self) -> u64 {
        self.clock += 1;
        self.clock
    }

    fn chosen(&self) -> Option<(&Track, Origin)> {
        let track = super::pick(self.players.values().map(|p| (&p.track, p.active)))?;
        let origin = self
            .players
            .values()
            .find(|p| std::ptr::eq(&raw const p.track, track))
            .map_or_else(Origin::default, |p| p.origin);
        Some((track, origin))
    }

    /// A name changed hands on the bus; `true`: a player to ask.
    fn owner_changed(&mut self, name: &str, old: &str, new: &str) -> bool {
        if !name.starts_with(PREFIX) || name == PROXY {
            return false;
        }
        if !old.is_empty() {
            self.players.remove(old);
            self.heard.remove(old);
        }
        if new.is_empty() {
            self.names.remove(name);
            return false;
        }
        self.names.insert(name.to_owned(), Some(new.to_owned()));
        true
    }

    /// A player's own message.
    fn said(&mut self, unique: &str, props: &HashMap<String, OwnedValue>) {
        let now = self.tick();
        // Its volume or its position: nothing an answer could undo.
        let news = props.contains_key("Metadata") || props.contains_key("PlaybackStatus");
        // (Any program can send such a message: not an endless list.)
        if news && (self.heard.len() < 256 || self.heard.contains_key(unique)) {
            self.heard.insert(unique.to_owned(), now);
        }
        self.update(unique, props);
    }

    /// A player's answer. `false`: it said something after it was asked, so
    /// the answer may be older than what is known; it is asked again.
    fn answered(&mut self, a: Answer) -> bool {
        match self.names.get_mut(&a.name) {
            // Left meanwhile, or another program took its name.
            None => return true,
            Some(Some(owner)) if *owner != a.unique => return true,
            Some(owner) => *owner = Some(a.unique.clone()),
        }
        let late = self.heard.get(&a.unique).is_some_and(|at| *at > a.asked);
        if self.players.contains_key(&a.unique) {
            if !late {
                self.update(&a.unique, &a.props);
            }
            return !late;
        }
        let (identity, pid) = a.about.unwrap_or_default();
        let mut track = Track {
            player: identity.unwrap_or_else(|| short_name(&a.name)),
            title: String::new(),
            artist: String::new(),
            playing: false,
            art: None,
        };
        apply(&mut track, &a.props);
        tracing::info!(player = %track.player, playing = track.playing, "media players: found");
        let active = if track.playing { self.tick() } else { 0 };
        self.players.insert(
            a.unique,
            Player {
                track,
                origin: Origin {
                    web: is_browser(&a.name),
                    pid,
                },
                active,
            },
        );
        !late
    }

    /// Applies a player's properties; it counts as active again when it
    /// starts playing or changes track.
    fn update(&mut self, unique: &str, props: &HashMap<String, OwnedValue>) {
        let now = self.tick();
        let Some(p) = self.players.get_mut(unique) else {
            return;
        };
        let before = p.track.clone();
        apply(&mut p.track, props);
        if p.track.playing && (!before.playing || !same_song(&before, &p.track)) {
            p.active = now;
        }
    }
}

fn same_song(a: &Track, b: &Track) -> bool {
    a.player == b.player && a.title == b.title && a.artist == b.artist && a.art == b.art
}

/// `org.mpris.MediaPlayer2.vlc.instance123` → `vlc`.
fn short_name(name: &str) -> String {
    let rest = name.strip_prefix(PREFIX).unwrap_or(name);
    rest.split('.').next().unwrap_or(rest).to_owned()
}

/// The player shows web pages, which choose their pictures themselves.
fn is_browser(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    const BROWSERS: [&str; 16] = [
        "browser",
        "firefox",
        "librewolf",
        "waterfox",
        "floorp",
        "zen",
        "chrom",
        "brave",
        "edge",
        "opera",
        "vivaldi",
        "epiphany",
        "falkon",
        "konqueror",
        "webkit",
        "thorium",
    ];
    BROWSERS.iter().any(|b| name.contains(b))
}

/// Asks the player `name` what it plays, and who it is the first time.
fn ask(
    asks: &mut JoinSet<Option<Answer>>,
    dbus: &zbus::fdo::DBusProxy<'static>,
    state: &State,
    name: &str,
    again: bool,
) {
    let known = state
        .names
        .get(name)
        .and_then(Option::as_ref)
        .is_some_and(|u| state.players.contains_key(u));
    let (dbus, name, asked) = (dbus.clone(), name.to_owned(), state.clock);
    asks.spawn(async move {
        let conn = dbus.inner().connection();
        let bus = || zbus::names::BusName::try_from(name.as_str()).ok();
        let owner = tokio::time::timeout(CALL, dbus.get_name_owner(bus()?)).await;
        let unique = owner.ok()?.ok()?.to_string();
        let props = properties(conn, &unique).await?;
        let about = if known {
            None
        } else {
            let pid = tokio::time::timeout(CALL, dbus.get_connection_unix_process_id(bus()?)).await;
            Some((identity(conn, &unique).await, pid.ok().and_then(Result::ok)))
        };
        Some(Answer {
            name,
            unique,
            props,
            about,
            asked,
            again,
        })
    });
}

/// A picture that was looked for.
type Picture = (Arc<str>, Result<Arc<Decoded>, CoverStatus>);

/// Looks for the picture at `url`, two at a time at most.
fn look(
    pictures: &mut JoinSet<Option<Picture>>,
    room: &Arc<tokio::sync::Semaphore>,
    shared: &Arc<Shared>,
    url: Arc<str>,
    origin: Origin,
) {
    // Only the latest one matters (one that already runs ends unheard).
    pictures.abort_all();
    let (room, shared) = (room.clone(), shared.clone());
    pictures.spawn(async move {
        let permit = room.acquire_owned().await.ok()?;
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let result = super::load(&shared, &url, origin);
            (url, result)
        })
        .await
        .ok()
    });
}

fn same_picture(a: &Picture, b: &Picture) -> bool {
    a.0 == b.0
        && match (&a.1, &b.1) {
            (Ok(a), Ok(b)) => a.id == b.id,
            (Err(a), Err(b)) => a == b,
            _ => false,
        }
}

async fn watch(conn: &zbus::Connection, shared: &Arc<Shared>) -> zbus::Result<()> {
    let dbus = zbus::fdo::DBusProxy::new(conn).await?;
    // Heard before the players are listed: none is missed in between.
    let coming = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .sender("org.freedesktop.DBus")?
        .interface("org.freedesktop.DBus")?
        .member("NameOwnerChanged")?
        .arg0ns(NAMESPACE)?
        .build();
    let mut coming = zbus::MessageStream::for_match_rule(coming, conn, Some(64)).await?;
    let changes = zbus::MatchRule::builder()
        .msg_type(zbus::message::Type::Signal)
        .interface("org.freedesktop.DBus.Properties")?
        .member("PropertiesChanged")?
        .path(PATH)?
        .arg(0, PLAYER)?
        .build();
    let mut changes = zbus::MessageStream::for_match_rule(changes, conn, Some(64)).await?;

    let mut state = State::default();
    let mut asks: JoinSet<Option<Answer>> = JoinSet::new();
    for name in dbus.list_names().await? {
        let name = name.as_str();
        if name.starts_with(PREFIX) && name != PROXY {
            state.names.insert(name.to_owned(), None);
            ask(&mut asks, &dbus, &state, name, false);
        }
    }

    // What is shown, and the picture that goes with it.
    let mut shown: Option<Track> = None;
    let mut picture: Option<Picture> = None;
    let mut pictures: JoinSet<Option<Picture>> = JoinSet::new();
    let room = Arc::new(tokio::sync::Semaphore::new(2));
    // When to look for the picture (again), tries that failed.
    let mut look_at: Option<Instant> = None;
    let mut settled = false;
    let mut failures = 0usize;
    let mut late_until: Option<Instant> = None;
    let mut gone_at: Option<Instant> = None;
    let mut online = shared.online();
    let mut refresh = tokio::time::interval_at(Instant::now() + REFRESH, REFRESH);
    refresh.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    let mut second = tokio::time::interval(Duration::from_secs(1));
    second.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);

    loop {
        // Something about the picture changed: shown again.
        let mut dirty = false;
        tokio::select! {
            msg = coming.next() => {
                // (No more messages: the bus is gone.)
                let Some(msg) = msg else { return Ok(()) };
                let Ok(msg) = msg else { continue };
                let body = msg.body();
                let Ok((name, old, new)) = body.deserialize::<(&str, &str, &str)>() else {
                    continue;
                };
                if state.owner_changed(name, old, new) {
                    ask(&mut asks, &dbus, &state, name, false);
                }
            }
            msg = changes.next() => {
                let Some(msg) = msg else { return Ok(()) };
                let Ok(msg) = msg else { continue };
                let header = msg.header();
                let Some(sender) = header.sender() else { continue };
                let body = msg.body();
                let Ok((_, props, invalidated)) =
                    body.deserialize::<(&str, HashMap<String, OwnedValue>, Vec<&str>)>()
                else {
                    continue;
                };
                state.said(sender.as_str(), &props);
                // Changed without saying to what.
                if invalidated.iter().any(|p| matches!(*p, "Metadata" | "PlaybackStatus")) {
                    let name = state.names.iter().find_map(|(name, owner)| {
                        (owner.as_deref() == Some(sender.as_str())).then(|| name.clone())
                    });
                    if let Some(name) = name {
                        ask(&mut asks, &dbus, &state, &name, false);
                    }
                }
            }
            Some(done) = asks.join_next(), if !asks.is_empty() => {
                if let Ok(Some(answer)) = done {
                    let (name, again) = (answer.name.clone(), answer.again);
                    // Once more at most: a player that never stops talking
                    // would be asked for ever, and it is known by now, its
                    // own messages say everything.
                    if !state.answered(answer) && !again {
                        ask(&mut asks, &dbus, &state, &name, true);
                    }
                }
            }
            Some(done) = pictures.join_next(), if !pictures.is_empty() => {
                if let Ok(Some(found)) = done {
                    match &found.1 {
                        Err(CoverStatus::Failed(why)) => {
                            tracing::info!("media players: cover not shown ({why})");
                            look_at = RETRIES.get(failures).map(|d| Instant::now() + *d);
                            failures += 1;
                        }
                        _ if !settled && found.0.starts_with("file:") => {
                            settled = true;
                            look_at = Some(Instant::now() + SETTLE);
                        }
                        _ => {}
                    }
                    if !picture.as_ref().is_some_and(|p| same_picture(p, &found)) {
                        picture = Some(found);
                        dirty = true;
                    }
                }
            }
            _ = refresh.tick() => {
                for name in state.names.keys() {
                    ask(&mut asks, &dbus, &state, name, false);
                }
            }
            _ = second.tick() => {
                // The download switch.
                if shared.online() != online {
                    online = shared.online();
                    failures = 0;
                    look_at = Some(Instant::now());
                }
            }
        }

        // What to show now. Once the last player left, what it played stays
        // a moment.
        let now = Instant::now();
        let (chosen, origin) = match state.chosen() {
            Some((track, origin)) => {
                gone_at = None;
                (Some(track.clone()), origin)
            }
            None if shown.is_none() => (None, Origin::default()),
            None if now < *gone_at.get_or_insert(now + shared.grace) => {
                look_at = None;
                (shown.clone(), Origin::default())
            }
            None => (None, Origin::default()),
        };
        let new_song = match (&chosen, &shown) {
            (Some(a), Some(b)) => !same_song(a, b),
            (a, b) => a.is_some() != b.is_some(),
        };
        if new_song {
            look_at = Some(now);
            settled = false;
            failures = 0;
            let without = chosen.as_ref().is_some_and(|t| t.art.is_none());
            late_until = without.then(|| now + LATE);
        }
        if late_until.is_some_and(|at| at <= now) {
            late_until = None;
            dirty = true;
        }
        if look_at.is_some_and(|at| at <= now) {
            look_at = None;
            match chosen.as_ref().and_then(|t| t.art.clone()) {
                Some(url) => look(&mut pictures, &room, shared, url, origin),
                None => pictures.abort_all(),
            }
        }
        if chosen == shown && !dirty {
            continue;
        }
        let status = match (chosen.as_ref().and_then(|t| t.art.as_ref()), &picture) {
            (None, _) if late_until.is_some() => Err(CoverStatus::Loading),
            (None, _) => Err(CoverStatus::Missing),
            (Some(url), Some((of, found))) if url == of => match found {
                Ok(d) => Ok(d),
                Err(why) => Err(why.clone()),
            },
            (Some(_), _) => Err(CoverStatus::Loading),
        };
        shared.publish(chosen.as_ref(), status);
        shown = chosen;
    }
}

/// The player's properties (`org.mpris.MediaPlayer2.Player`), within
/// [`CALL`].
async fn properties(conn: &zbus::Connection, bus: &str) -> Option<HashMap<String, OwnedValue>> {
    let call = conn.call_method(
        Some(bus),
        PATH,
        Some("org.freedesktop.DBus.Properties"),
        "GetAll",
        &(PLAYER,),
    );
    let reply = tokio::time::timeout(CALL, call).await.ok()?.ok()?;
    reply.body().deserialize().ok()
}

/// The player's own name ("Spotify", "Mozilla Firefox").
async fn identity(conn: &zbus::Connection, bus: &str) -> Option<String> {
    let call = conn.call_method(
        Some(bus),
        PATH,
        Some("org.freedesktop.DBus.Properties"),
        "Get",
        &(NAMESPACE, "Identity"),
    );
    let reply = tokio::time::timeout(CALL, call).await.ok()?.ok()?;
    let value: OwnedValue = reply.body().deserialize().ok()?;
    text(&value).map(|s| one_line(&s)).filter(|s| !s.is_empty())
}

/// Applies `PlaybackStatus` and `Metadata` to `track`.
fn apply(track: &mut Track, props: &HashMap<String, OwnedValue>) {
    if let Some(status) = props.get("PlaybackStatus").and_then(|v| text(v)) {
        track.playing = status == "Playing";
    }
    if let Some(meta) = props.get("Metadata") {
        let entries = dict(meta);
        let get = |key: &str| entries.iter().find(|(k, _)| k == key).map(|(_, v)| *v);
        track.title = get("xesam:title")
            .and_then(text)
            .map(|t| one_line(&t))
            .unwrap_or_default();
        track.artist = get("xesam:artist")
            .map(|v| one_line(&texts(v).join(", ")))
            .unwrap_or_default();
        track.art = get("mpris:artUrl")
            .and_then(text)
            .map(|u| u.trim().to_owned())
            .filter(|u| !u.is_empty())
            .map(Into::into);
    }
}

fn text(v: &Value<'_>) -> Option<String> {
    match v {
        Value::Str(s) => Some(s.as_str().to_owned()),
        Value::ObjectPath(p) => Some(p.as_str().to_owned()),
        Value::Value(inner) => text(inner),
        _ => None,
    }
}

fn texts(v: &Value<'_>) -> Vec<String> {
    match v {
        Value::Array(a) => a.iter().filter_map(text).collect(),
        Value::Value(inner) => texts(inner),
        other => text(other).into_iter().collect(),
    }
}

fn dict<'a>(v: &'a Value<'a>) -> Vec<(String, &'a Value<'a>)> {
    match v {
        Value::Dict(d) => d.iter().filter_map(|(k, v)| Some((text(k)?, v))).collect(),
        Value::Value(inner) => dict(inner),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::NowPlaying;
    use super::*;
    use tokio::sync::mpsc::UnboundedReceiver;
    use zbus::zvariant::{Dict, Signature, Str};

    fn string(s: &str) -> OwnedValue {
        OwnedValue::from(Str::from(s.to_owned()))
    }

    fn metadata(title: &str, artists: &[&str], art: &str) -> OwnedValue {
        let mut d = Dict::new(&Signature::Str, &Signature::Variant);
        let mut add = |key: &str, value: Value<'static>| {
            d.append(Value::from(key.to_owned()), Value::Value(Box::new(value)))
                .unwrap();
        };
        let artists: Vec<String> = artists.iter().map(|a| (*a).to_owned()).collect();
        add("xesam:title", Value::from(title.to_owned()));
        add("xesam:artist", Value::from(artists));
        add("mpris:artUrl", Value::from(art.to_owned()));
        Value::Dict(d).try_into().unwrap()
    }

    fn status(s: &str) -> HashMap<String, OwnedValue> {
        HashMap::from([("PlaybackStatus".to_owned(), string(s))])
    }

    fn song(title: &str, art: &str) -> HashMap<String, OwnedValue> {
        HashMap::from([("Metadata".to_owned(), metadata(title, &[], art))])
    }

    #[test]
    fn properties_become_a_track() {
        let mut props = status("Playing");
        props.insert(
            "Metadata".to_owned(),
            metadata("Song\nof  the day", &["A", "B"], "file:///tmp/c.png"),
        );
        let mut t = Track {
            player: "p".into(),
            title: String::new(),
            artist: String::new(),
            playing: false,
            art: None,
        };
        apply(&mut t, &props);
        assert!(t.playing);
        assert_eq!(t.title, "Song of the day");
        assert_eq!(t.artist, "A, B");
        assert_eq!(t.art.as_deref(), Some("file:///tmp/c.png"));
        // Paused, then a track without picture.
        apply(&mut t, &status("Paused"));
        assert!(!t.playing);
        assert_eq!(t.title, "Song of the day", "untouched without Metadata");
        apply(&mut t, &song("Radio", ""));
        assert_eq!(t.art, None);
        assert_eq!(t.artist, "");
    }

    fn answer(name: &str, unique: &str, props: HashMap<String, OwnedValue>, asked: u64) -> Answer {
        Answer {
            name: format!("{PREFIX}{name}"),
            unique: unique.into(),
            props,
            about: Some((None, Some(7))),
            asked,
            again: false,
        }
    }

    #[test]
    fn a_player_counts_as_active_when_it_starts_or_changes_track() {
        let mut state = State::default();
        assert!(state.owner_changed("org.mpris.MediaPlayer2.a", "", ":1.1"));
        assert!(state.owner_changed("org.mpris.MediaPlayer2.firefox.instance_1", "", ":1.2"));
        assert!(state.answered(answer("a", ":1.1", status("Playing"), 0)));
        assert!(state.answered(answer("firefox.instance_1", ":1.2", status("Paused"), 0)));
        assert_eq!(state.chosen().unwrap().0.player, "a");
        state.said(":1.2", &status("Playing"));
        let (track, origin) = state.chosen().unwrap();
        assert_eq!(track.player, "firefox", "it started last");
        assert_eq!(
            origin,
            Origin {
                web: true,
                pid: Some(7)
            }
        );
        // Still playing, nothing new: the time it started stays.
        let started = state.players[":1.2"].active;
        state.said(":1.2", &status("Playing"));
        assert_eq!(state.players[":1.2"].active, started);
        // The other one changes track: it is the latest now.
        state.said(":1.1", &song("Next", "file:///x"));
        assert_eq!(state.chosen().unwrap().0.title, "Next");
        // It pauses: the browser again. It leaves: nothing but the browser.
        state.said(":1.1", &status("Paused"));
        assert_eq!(state.chosen().unwrap().0.player, "firefox");
        assert!(!state.owner_changed("org.mpris.MediaPlayer2.firefox.instance_1", ":1.2", ""));
        assert_eq!(state.chosen().unwrap().0.player, "a");
        assert!(!state.owner_changed("org.mpris.MediaPlayer2.a", ":1.1", ""));
        assert!(state.chosen().is_none());
        // Strangers and the proxy of the other players change nothing.
        state.said(":9.9", &status("Playing"));
        assert!(!state.owner_changed(PROXY, "", ":1.3"));
        assert!(!state.owner_changed("org.example.other", "", ":1.4"));
        assert!(state.chosen().is_none());
    }

    #[test]
    fn late_answers_never_undo_news() {
        let mut state = State::default();
        state.owner_changed("org.mpris.MediaPlayer2.a", "", ":1.1");
        assert!(state.answered(answer("a", ":1.1", song("One", ""), 0)));
        // Asked, then it says it plays another song, then the answer comes:
        // possibly from before.
        let asked = state.clock;
        state.said(":1.1", &song("Two", ""));
        assert!(
            !state.answered(answer("a", ":1.1", song("One", ""), asked)),
            "to be asked again"
        );
        assert_eq!(state.chosen().unwrap().0.title, "Two");
        let asked = state.clock;
        assert!(state.answered(answer("a", ":1.1", song("Three", ""), asked)));
        assert_eq!(state.chosen().unwrap().0.title, "Three");
        // Its volume meanwhile: the answer is still the newest.
        let asked = state.clock;
        let volume = HashMap::from([(
            "Volume".to_owned(),
            Value::from(0.5).try_to_owned().unwrap(),
        )]);
        state.said(":1.1", &volume);
        assert!(state.answered(answer("a", ":1.1", song("Four", ""), asked)));
        assert_eq!(state.chosen().unwrap().0.title, "Four");
        // A player that left before it answered is not added.
        state.owner_changed("org.mpris.MediaPlayer2.b", "", ":1.2");
        state.owner_changed("org.mpris.MediaPlayer2.b", ":1.2", "");
        assert!(state.answered(answer("b", ":1.2", status("Playing"), state.clock)));
        assert_eq!(state.players.len(), 1);
        // Nor the old owner of a name taken over.
        state.owner_changed("org.mpris.MediaPlayer2.a", ":1.1", ":1.5");
        assert!(state.answered(answer("a", ":1.1", status("Playing"), state.clock)));
        assert!(state.players.is_empty());
    }

    #[test]
    fn names_of_players() {
        assert_eq!(short_name("org.mpris.MediaPlayer2.vlc.instance12"), "vlc");
        assert_eq!(short_name("org.mpris.MediaPlayer2.spotify"), "spotify");
        assert!(is_browser(
            "org.mpris.MediaPlayer2.plasma-browser-integration"
        ));
        assert!(is_browser("org.mpris.MediaPlayer2.chromium.instance2"));
        assert!(!is_browser("org.mpris.MediaPlayer2.spotify"));
    }

    /// A player of its own on a private session bus.
    struct MockPlayer {
        status: String,
        title: String,
        art: String,
    }

    #[zbus::interface(name = "org.mpris.MediaPlayer2.Player")]
    impl MockPlayer {
        #[zbus(property)]
        fn playback_status(&self) -> String {
            self.status.clone()
        }
        #[zbus(property)]
        fn metadata(&self) -> HashMap<String, OwnedValue> {
            HashMap::from([
                ("xesam:title".to_owned(), string(&self.title)),
                ("mpris:artUrl".to_owned(), string(&self.art)),
            ])
        }
    }

    struct MockRoot(&'static str);

    #[zbus::interface(name = "org.mpris.MediaPlayer2")]
    impl MockRoot {
        #[zbus(property)]
        fn identity(&self) -> String {
            self.0.into()
        }
    }

    fn png(path: &std::path::Path, rgb: [u8; 3]) -> String {
        let img = image::RgbImage::from_pixel(40, 40, image::Rgb(rgb));
        image::DynamicImage::ImageRgb8(img).save(path).unwrap();
        format!("file://{}", path.display())
    }

    /// A private bus, stopped when the test ends, however it ends (a daemon
    /// left behind would keep the test's output open).
    struct PrivateBus {
        daemon: std::process::Child,
        address: String,
    }

    impl PrivateBus {
        fn start() -> Option<Self> {
            use std::io::Read;
            let mut daemon = std::process::Command::new("dbus-daemon")
                .args(["--session", "--nofork", "--print-address=1"])
                .stdout(std::process::Stdio::piped())
                .stderr(std::process::Stdio::null())
                .spawn()
                .ok()?;
            let mut address = String::new();
            let out = daemon.stdout.as_mut().unwrap();
            let mut byte = [0u8; 1];
            while out.read(&mut byte).unwrap_or(0) == 1 && byte[0] != b'\n' {
                address.push(byte[0] as char);
            }
            Some(Self { daemon, address })
        }

        fn connect(&self) -> zbus::connection::Builder<'_> {
            zbus::connection::Builder::address(self.address.as_str()).unwrap()
        }

        async fn player(
            &self,
            name: &str,
            says: &'static str,
            title: &str,
            art: &str,
        ) -> zbus::Connection {
            self.connect()
                .name(format!("{PREFIX}{name}"))
                .unwrap()
                .serve_at(PATH, MockRoot(says))
                .unwrap()
                .serve_at(
                    PATH,
                    MockPlayer {
                        status: "Playing".into(),
                        title: title.into(),
                        art: art.into(),
                    },
                )
                .unwrap()
                .build()
                .await
                .expect("mock player")
        }
    }

    impl Drop for PrivateBus {
        fn drop(&mut self) {
            let _ = self.daemon.kill();
            let _ = self.daemon.wait();
        }
    }

    async fn report(
        rx: &mut UnboundedReceiver<Option<NowPlaying>>,
        what: &str,
        ok: impl Fn(Option<&NowPlaying>) -> bool,
    ) -> Option<NowPlaying> {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            match tokio::time::timeout_at(deadline, rx.recv()).await {
                Ok(Some(now)) if ok(now.as_ref()) => return now,
                Ok(Some(_)) => {}
                _ => panic!("timed out waiting for: {what}"),
            }
        }
    }

    fn shows(title: &'static str) -> impl Fn(Option<&NowPlaying>) -> bool {
        move |now| {
            now.is_some_and(|n| n.title == title && matches!(n.cover, CoverStatus::Shown { .. }))
        }
    }

    /// The whole way, on a real bus: players that come after TuxRGB, one of
    /// them frozen, change song, pause, take over from each other and quit.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn players_on_the_session_bus_feed_the_effect() {
        let Some(bus) = PrivateBus::start() else {
            eprintln!("no dbus-daemon: skipped");
            return;
        };
        let dir = std::env::temp_dir().join(format!("tuxrgb-mpris-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let red = png(&dir.join("red.png"), [230, 20, 30]);
        let blue = png(&dir.join("blue.png"), [20, 40, 230]);
        let green = png(&dir.join("green.png"), [20, 220, 60]);

        let watcher = bus.connect().build().await.unwrap();
        let inputs = tuxrgb_core::SharedInputs::default();
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let shared = Arc::new(Shared::new(
            inputs.clone(),
            false,
            Duration::from_millis(300),
            Arc::new(move |now| {
                let _ = tx.send(now);
            }),
        ));
        let task = tokio::spawn({
            let shared = shared.clone();
            async move { watch(&watcher, &shared).await }
        });
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert!(rx.try_recv().is_err(), "no player: nothing to say");

        // A player that never answers (no object behind its name).
        let frozen = bus
            .connect()
            .name(format!("{PREFIX}frozen"))
            .unwrap()
            .build()
            .await
            .unwrap();
        // One that does: shown without waiting for the other.
        let started = Instant::now();
        let first = bus.player("first", "First Player", "Song A", &red).await;
        let a = report(&mut rx, "song A", shows("Song A")).await.unwrap();
        assert!(started.elapsed() < Duration::from_millis(1500), "at once");
        assert_eq!(a.player, "First Player");
        assert!(a.playing);
        let cover_a = inputs.latest_cover().expect("cover on the LEDs");
        assert!(cover_a.palette[0].r > 200, "{:?}", cover_a.palette);

        // Next song, another picture.
        let iface = first
            .object_server()
            .interface::<_, MockPlayer>(PATH)
            .await
            .unwrap();
        {
            let mut p = iface.get_mut().await;
            (p.title, p.art) = ("Song B".into(), blue);
            p.metadata_changed(iface.signal_emitter()).await.unwrap();
        }
        report(&mut rx, "song B", shows("Song B")).await;
        let cover_b = inputs.latest_cover().unwrap();
        assert_ne!(cover_b.id, cover_a.id, "a new picture fades in");
        assert!(cover_b.palette[0].b > 200, "{:?}", cover_b.palette);

        // Paused: still shown, as paused.
        {
            let mut p = iface.get_mut().await;
            p.status = "Paused".into();
            p.playback_status_changed(iface.signal_emitter())
                .await
                .unwrap();
        }
        report(&mut rx, "paused", |n| n.is_some_and(|n| !n.playing)).await;
        assert!(!inputs.latest_cover().unwrap().playing);

        // Another player starts: it takes over, then leaves.
        let second = bus.player("second", "Second Player", "Video", &green).await;
        let v = report(&mut rx, "the other player", shows("Video"))
            .await
            .unwrap();
        assert_eq!(v.player, "Second Player");
        second.close().await.unwrap();
        report(&mut rx, "back to the first", shows("Song B")).await;

        // The same file with another picture in it, for a new title.
        std::fs::copy(dir.join("green.png"), dir.join("blue.png")).unwrap();
        {
            let mut p = iface.get_mut().await;
            p.title = "Song C".into();
            p.metadata_changed(iface.signal_emitter()).await.unwrap();
        }
        report(&mut rx, "song C, green", |n| {
            n.is_some_and(|n| {
                n.title == "Song C"
                    && matches!(&n.cover, CoverStatus::Shown { palette, .. } if palette[0].g > 200)
            })
        })
        .await;

        // A title first, its picture a moment later, as Firefox does: the
        // previous one stays on the LEDs meanwhile.
        let red_again = png(&dir.join("red2.png"), [230, 20, 30]);
        {
            let mut p = iface.get_mut().await;
            (p.title, p.art) = ("Song D".into(), String::new());
            p.metadata_changed(iface.signal_emitter()).await.unwrap();
        }
        let d = report(&mut rx, "song D", |n| {
            n.is_some_and(|n| n.title == "Song D")
        })
        .await
        .unwrap();
        assert_eq!(d.cover, CoverStatus::Loading);
        assert!(inputs.latest_cover().unwrap().palette[0].g > 200, "stays");
        {
            let mut p = iface.get_mut().await;
            p.art = red_again;
            p.metadata_changed(iface.signal_emitter()).await.unwrap();
        }
        report(&mut rx, "song D, red", shows("Song D")).await;
        assert!(inputs.latest_cover().unwrap().palette[0].r > 200);
        // None ever comes: the desktop's colours, a little later.
        {
            let mut p = iface.get_mut().await;
            (p.title, p.art) = ("Song E".into(), String::new());
            p.metadata_changed(iface.signal_emitter()).await.unwrap();
        }
        let started = Instant::now();
        report(&mut rx, "song E", |n| {
            n.is_some_and(|n| n.title == "Song E" && n.cover == CoverStatus::Missing)
        })
        .await;
        assert!(started.elapsed() >= LATE - Duration::from_millis(100));
        assert!(inputs.latest_cover().is_none());

        // The last one quits: nothing, after the grace period (a frozen
        // player has nothing to show).
        drop(iface);
        first.close().await.unwrap();
        report(&mut rx, "nothing left", |n| n.is_none()).await;
        assert!(inputs.latest_cover().is_none());

        task.abort();
        drop(frozen);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
