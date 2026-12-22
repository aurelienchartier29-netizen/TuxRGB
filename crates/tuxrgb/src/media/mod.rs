//! What is playing, for the "Pochette" effect (TuxRGB 4.7): the music and
//! video players of the desktop – MPRIS on Linux (Spotify, Firefox and
//! Chromium for YouTube, VLC, Elisa, mpv…), the media sessions of Windows –,
//! the cover art of what they play, made into the effect's input, and what
//! the Effects page shows of it.
//!
//! Runs only while an effect needs it. Pictures are read from the files
//! players point to, or downloaded when a player only gives a web address
//! (Spotify), which the effect's "Télécharger les pochettes en ligne"
//! switch can forbid. Every picture is size-limited and decoded by pure
//! Rust decoders with limits: a player cannot make TuxRGB read a device,
//! wait forever or fill the memory.

#[cfg(target_os = "linux")]
mod mpris;
#[cfg(windows)]
mod smtc;

use std::collections::VecDeque;
use std::io::Read;
use std::net::{IpAddr, SocketAddr, ToSocketAddrs};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tuxrgb_core::cover::CoverArt;
use tuxrgb_core::signal::lock;
use tuxrgb_core::{Rgb, SharedInputs};

/// Largest picture file read or downloaded.
const MAX_BYTES: u64 = 16 << 20;
/// Largest picture decoded, pixels per side.
const MAX_SIDE: u32 = 6000;
/// Most memory a decoder may take, for the moment it works.
const MAX_ALLOC: u64 = 160 << 20;
/// Side of the thumbnail the Effects page shows.
const THUMBNAIL: u32 = 128;
/// Pictures kept, for players that go back and forth (a playlist).
const CACHE: usize = 6;
/// When the last player leaves, its cover stays that long: the next
/// video of a playlist often comes with a new player.
pub const GRACE: Duration = Duration::from_secs(8);

/// What the Effects page shows of what is playing.
#[derive(Clone, Debug, PartialEq)]
pub struct NowPlaying {
    /// The player ("Spotify", "Mozilla Firefox"…).
    pub player: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    pub cover: CoverStatus,
}

#[derive(Clone, Debug, PartialEq)]
pub enum CoverStatus {
    Loading,
    /// The picture, small, and its dominant colours.
    Shown {
        thumbnail: Thumbnail,
        palette: Vec<Rgb>,
    },
    /// The player gives no picture.
    Missing,
    /// Only on the web, and downloading is off.
    Online,
    /// The picture could not be read.
    Failed(String),
}

/// RGBA pixels of a small square picture.
#[derive(Clone, PartialEq)]
pub struct Thumbnail {
    pub width: u32,
    pub height: u32,
    pub rgba: Arc<Vec<u8>>,
}

impl std::fmt::Debug for Thumbnail {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Thumbnail({}×{})", self.width, self.height)
    }
}

/// What a player says it plays.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Track {
    pub player: String,
    pub title: String,
    pub artist: String,
    pub playing: bool,
    /// Address of its picture (Linux, `mpris:artUrl`): `file://`,
    /// `https://`, `http://` (local network only) or `data:`. Shared: a
    /// `data:` address can be large.
    pub art: Option<Arc<str>>,
}

/// Who gives an address: decides what it may point to.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(windows, allow(dead_code))]
pub(crate) struct Origin {
    /// A browser: the address may come from a web page.
    pub web: bool,
    /// The player's process, for a picture inside its sandbox.
    pub pid: Option<u32>,
}

/// A decoded picture, ready to be shown.
#[derive(Debug)]
pub(crate) struct Decoded {
    id: u64,
    pixels: Vec<[f32; 3]>,
    palette: Vec<Rgb>,
    thumbnail: Thumbnail,
}

/// Reports what is playing to the interface (`None`: nothing).
pub type Report = Arc<dyn Fn(Option<NowPlaying>) + Send + Sync>;

/// What the watchers share: the effect's input, the interface, the
/// download switch, the pictures decoded lately.
pub(crate) struct Shared {
    inputs: SharedInputs,
    report: Report,
    online: AtomicBool,
    cache: Mutex<VecDeque<Arc<Decoded>>>,
    /// How long a cover stays once nothing plays ([`GRACE`]).
    grace: Duration,
    /// `false` once stopped: nothing is published any more, even by a
    /// thread that is still finishing.
    open: Mutex<bool>,
}

impl Shared {
    fn new(inputs: SharedInputs, online: bool, grace: Duration, report: Report) -> Self {
        Self {
            inputs,
            report,
            online: AtomicBool::new(online),
            cache: Mutex::new(VecDeque::new()),
            grace,
            open: Mutex::new(true),
        }
    }

    fn online(&self) -> bool {
        self.online.load(Ordering::Relaxed)
    }

    fn cached(&self, id: u64) -> Option<Arc<Decoded>> {
        lock(&self.cache).iter().find(|d| d.id == id).cloned()
    }

    fn remember(&self, decoded: Arc<Decoded>) {
        let mut cache = lock(&self.cache);
        cache.retain(|d| d.id != decoded.id);
        cache.push_front(decoded);
        cache.truncate(CACHE);
    }

    /// Shows `track` with its picture, or the reason there is none.
    fn publish(&self, track: Option<&Track>, cover: Result<&Arc<Decoded>, CoverStatus>) {
        let open = lock(&self.open);
        if !*open {
            return;
        }
        let Some(track) = track else {
            self.inputs.set_cover(None);
            (self.report)(None);
            return;
        };
        let status = match cover {
            Ok(d) => {
                self.inputs.set_cover(Some(Arc::new(CoverArt {
                    id: d.id,
                    pixels: d.pixels.clone(),
                    palette: d.palette.clone(),
                    playing: track.playing,
                })));
                CoverStatus::Shown {
                    thumbnail: d.thumbnail.clone(),
                    palette: d.palette.clone(),
                }
            }
            Err(status) => {
                // No picture: the effect shows the desktop colours. While a
                // new one loads, the previous picture stays.
                if status != CoverStatus::Loading {
                    self.inputs.set_cover(None);
                }
                status
            }
        };
        (self.report)(Some(NowPlaying {
            player: track.player.clone(),
            title: track.title.clone(),
            artist: track.artist.clone(),
            playing: track.playing,
            cover: status,
        }));
    }

    /// The end: the effect goes back to the desktop colours, whatever a
    /// late thread says.
    fn close(&self) {
        *lock(&self.open) = false;
        self.inputs.set_cover(None);
        (self.report)(None);
    }
}

/// Watches the players while an effect shows covers.
pub struct MediaWatch {
    shared: Arc<Shared>,
    #[cfg(target_os = "linux")]
    task: tokio::task::JoinHandle<()>,
    #[cfg(windows)]
    stop: Arc<AtomicBool>,
}

impl MediaWatch {
    /// Starts watching (inside the tokio runtime).
    pub fn start(inputs: SharedInputs, online: bool, report: Report) -> Self {
        let shared = Arc::new(Shared::new(inputs, online, GRACE, report));
        tracing::info!(online, "media players: watching");
        #[cfg(target_os = "linux")]
        {
            let task = tokio::spawn(mpris::run(shared.clone()));
            Self { shared, task }
        }
        #[cfg(windows)]
        {
            let stop = Arc::new(AtomicBool::new(false));
            let spawned = std::thread::Builder::new()
                .name("tuxrgb-media".into())
                .spawn({
                    let (shared, stop) = (shared.clone(), stop.clone());
                    move || smtc::run(&shared, &stop)
                });
            if let Err(e) = spawned {
                tracing::warn!("media players: {e}");
            }
            Self { shared, stop }
        }
        #[cfg(not(any(target_os = "linux", windows)))]
        {
            Self { shared }
        }
    }

    /// The download switch changed: the picture is looked for again.
    pub fn set_online(&self, online: bool) {
        self.shared.online.store(online, Ordering::Relaxed);
    }

    pub fn online(&self) -> bool {
        self.shared.online()
    }

    /// Stops watching; the effect goes back to the desktop colours. Never
    /// waits for a player: a thread or a download still busy ends on its
    /// own, unheard.
    pub fn stop(self) {
        #[cfg(target_os = "linux")]
        self.task.abort();
        #[cfg(windows)]
        self.stop.store(true, Ordering::Relaxed);
        self.shared.close();
        tracing::info!("media players: stopped");
    }
}

/// The player to follow: the one that started playing last; when none
/// plays, the one paused last. Two players playing the same thing (a
/// browser and KDE's browser integration): the one whose picture is a
/// local file.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn pick<'a>(
    players: impl Iterator<Item = (&'a Track, u64)> + Clone,
) -> Option<&'a Track> {
    let best = |playing: bool| {
        players
            .clone()
            .filter(|(t, _)| t.playing == playing)
            .max_by_key(|(_, at)| *at)
            .map(|(t, _)| t)
    };
    let chosen = best(true).or_else(|| best(false))?;
    let local = |t: &Track| t.art.as_ref().is_some_and(|u| u.starts_with("file:"));
    if local(chosen) {
        return Some(chosen);
    }
    players
        .map(|(t, _)| t)
        .find(|t| {
            t.playing == chosen.playing
                && local(t)
                && !t.title.is_empty()
                && t.title.eq_ignore_ascii_case(&chosen.title)
        })
        .or(Some(chosen))
}

/// A name or title as one line of text: no line break, no control or
/// direction character, not endless.
pub(crate) fn one_line(text: &str) -> String {
    const MAX: usize = 160;
    let odd =
        |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let words: Vec<&str> = text
        .split(|c: char| c.is_whitespace() || odd(c))
        .filter(|w| !w.is_empty())
        .collect();
    let line = words.join(" ");
    match line.char_indices().nth(MAX) {
        Some((end, _)) => format!("{}…", line[..end].trim_end()),
        None => line,
    }
}

/// A stable id for a picture (never 0, never a stand-in's: the top bit is
/// left clear).
fn picture_id(of: &impl std::hash::Hash) -> u64 {
    use std::hash::Hasher;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    of.hash(&mut h);
    (h.finish() >> 1) | 1
}

fn failed(why: &str) -> CoverStatus {
    CoverStatus::Failed(crate::i18n::t(why).to_owned())
}

/// The picture at `url`: one seen lately, or read – downloaded, when that
/// is allowed – and decoded. Blocks: never on the async runtime.
#[cfg_attr(windows, allow(dead_code))]
pub(crate) fn load(
    shared: &Shared,
    url: &str,
    origin: Origin,
) -> Result<Arc<Decoded>, CoverStatus> {
    let scheme = url
        .split(':')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let (id, bytes) = match scheme.as_str() {
        "file" => {
            let path = file_path(url).ok_or_else(|| failed("adresse de fichier illisible"))?;
            let (file, meta) = open_file(&path, origin.pid)?;
            // The file as it is now: some players write every cover over
            // the previous one.
            let id = picture_id(&(url, meta.modified().ok(), meta.len()));
            if let Some(d) = shared.cached(id) {
                return Ok(d);
            }
            (id, read_file(file, meta.len())?)
        }
        "data" => {
            let id = picture_id(&url);
            if let Some(d) = shared.cached(id) {
                return Ok(d);
            }
            (
                id,
                data_uri(url).ok_or_else(|| failed("image intégrée illisible"))?,
            )
        }
        "https" | "http" => {
            if !shared.online() {
                return Err(CoverStatus::Online);
            }
            let id = picture_id(&url);
            if let Some(d) = shared.cached(id) {
                return Ok(d);
            }
            (id, download(url, scheme == "https", origin.web)?)
        }
        _ => return Err(failed("adresse non prise en charge")),
    };
    let decoded = Arc::new(decode(id, &bytes).map_err(CoverStatus::Failed)?);
    shared.remember(decoded.clone());
    Ok(decoded)
}

/// `file:///a/b%20c.jpg` (or `file://localhost/…`) → `/a/b c.jpg`.
fn file_path(url: &str) -> Option<PathBuf> {
    let (head, rest) = (url.get(..7)?, url.get(7..)?);
    if !head.eq_ignore_ascii_case("file://") {
        return None;
    }
    let path = rest.strip_prefix("localhost").unwrap_or(rest);
    let path = path.split(['?', '#']).next()?;
    if !path.starts_with('/') {
        return None;
    }
    let bytes = percent_decode(path)?;
    #[cfg(unix)]
    {
        use std::os::unix::ffi::OsStringExt;
        Some(std::ffi::OsString::from_vec(bytes).into())
    }
    #[cfg(not(unix))]
    {
        String::from_utf8(bytes).ok().map(Into::into)
    }
}

fn percent_decode(s: &str) -> Option<Vec<u8>> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' {
            let hex = s.get(i + 1..i + 3)?;
            out.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    (!out.contains(&0)).then_some(out)
}

/// Opens a regular file – never a device or a pipe, that would block. A
/// file that is not there is looked for in the player's sandbox: Flatpak
/// and Snap applications have a `/tmp` of their own.
fn open_file(
    path: &Path,
    pid: Option<u32>,
) -> Result<(std::fs::File, std::fs::Metadata), CoverStatus> {
    let mut options = std::fs::OpenOptions::new();
    options.read(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.custom_flags(libc::O_NONBLOCK | libc::O_NOCTTY);
    }
    let opened = options.open(path);
    // The player may be in a sandbox, with files of its own.
    #[cfg(target_os = "linux")]
    let opened = match (opened, pid, path.strip_prefix("/")) {
        (Err(e), Some(pid), Ok(inside)) if e.kind() == std::io::ErrorKind::NotFound => {
            let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from);
            sandbox_roots(Path::new("/proc"), runtime.as_deref(), pid)
                .iter()
                .find_map(|root| options.open(root.join(inside)).ok())
                .ok_or(e)
        }
        (opened, ..) => opened,
    };
    #[cfg(not(target_os = "linux"))]
    let _ = pid;
    let file = opened.map_err(|e| {
        tracing::debug!("cover {}: {e}", path.display());
        failed("fichier introuvable")
    })?;
    let meta = file.metadata().map_err(|_| failed("fichier introuvable"))?;
    if !meta.is_file() {
        return Err(failed("ce n'est pas une image"));
    }
    Ok((file, meta))
}

/// The file systems the process `pid` may see instead of ours. Flatpak: the
/// bus connection belongs to the sandbox's D-Bus proxy, whose
/// `.flatpak-info` names the instance, and the instance's folder gives the
/// process of the application.
#[cfg(target_os = "linux")]
fn sandbox_roots(proc: &Path, runtime: Option<&Path>, pid: u32) -> Vec<PathBuf> {
    let own = proc.join(pid.to_string()).join("root");
    let mut roots = Vec::new();
    if let Some(runtime) = runtime
        && let Ok(info) = std::fs::read_to_string(own.join(".flatpak-info"))
        && let Some(instance) = info.lines().find_map(|l| l.strip_prefix("instance-id="))
        && !instance.is_empty()
        && instance.bytes().all(|b| b.is_ascii_digit())
        && let Ok(json) = std::fs::read_to_string(
            runtime
                .join(".flatpak")
                .join(instance)
                .join("bwrapinfo.json"),
        )
        && let Ok(json) = serde_json::from_str::<serde_json::Value>(&json)
        && let Some(child) = json.get("child-pid").and_then(serde_json::Value::as_u64)
    {
        roots.push(proc.join(child.to_string()).join("root"));
    }
    roots.push(own);
    roots
}

/// The whole file, at most [`MAX_BYTES`].
fn read_file(file: std::fs::File, len: u64) -> Result<Vec<u8>, CoverStatus> {
    if len > MAX_BYTES {
        return Err(failed("image trop lourde"));
    }
    let mut bytes = Vec::with_capacity(len as usize);
    file.take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failed("fichier illisible"))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(failed("image trop lourde"));
    }
    Ok(bytes)
}

/// `data:image/png;base64,…`.
fn data_uri(url: &str) -> Option<Vec<u8>> {
    let (head, data) = url.get(5..)?.split_once(',')?;
    if data.len() as u64 > MAX_BYTES * 4 / 3 + 4 {
        return None;
    }
    if head.ends_with(";base64") {
        base64(data)
    } else {
        percent_decode(data)
    }
}

fn base64(s: &str) -> Option<Vec<u8>> {
    let value = |c: u8| -> Option<u32> {
        Some(u32::from(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        }))
    };
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0u32);
    for &c in s.as_bytes() {
        if c == b'=' {
            break;
        }
        if c.is_ascii_whitespace() {
            continue;
        }
        acc = (acc << 6) | value(c)?;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
            acc &= (1 << bits) - 1;
        }
    }
    Some(out)
}

/// This machine or its local network.
fn is_local(ip: IpAddr) -> bool {
    match ip.to_canonical() {
        IpAddr::V4(ip) => ip.is_loopback() || ip.is_private() || ip.is_link_local(),
        IpAddr::V6(ip) => {
            let first = ip.segments()[0];
            ip.is_loopback() || (first & 0xfe00) == 0xfc00 || (first & 0xffc0) == 0xfe80
        }
    }
}

/// The addresses plain HTTP may connect to: those of the local network (a
/// media server). Checked on the addresses really used, whatever the name.
fn local_addresses(netloc: &str) -> std::io::Result<Vec<SocketAddr>> {
    let found: Vec<SocketAddr> = netloc
        .to_socket_addrs()?
        .filter(|a| is_local(a.ip()))
        .collect();
    if found.is_empty() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "not on the local network",
        ));
    }
    Ok(found)
}

/// HTTPS anywhere (redirects stay in HTTPS). Plain HTTP on the local
/// network only, and never for a browser: a web page could aim it at the
/// router or any other device. At most [`MAX_BYTES`], twelve seconds.
fn download(url: &str, https: bool, web: bool) -> Result<Vec<u8>, CoverStatus> {
    let insecure = || failed("adresse non sécurisée (http) refusée");
    if !https && web {
        return Err(insecure());
    }
    let builder = ureq::AgentBuilder::new()
        .timeout_connect(Duration::from_secs(5))
        .timeout(Duration::from_secs(12))
        .user_agent(concat!("TuxRGB/", env!("CARGO_PKG_VERSION")));
    let agent = if https {
        builder.https_only(true).redirects(3).build()
    } else {
        builder
            .redirects(0)
            .try_proxy_from_env(false)
            .resolver(local_addresses)
            .build()
    };
    let response = agent.get(url).call().map_err(|e| {
        tracing::info!("cover download: {e}");
        if !https && e.kind() == ureq::ErrorKind::Dns {
            insecure()
        } else {
            failed("téléchargement impossible")
        }
    })?;
    if response
        .header("Content-Length")
        .and_then(|l| l.trim().parse::<u64>().ok())
        .is_some_and(|l| l > MAX_BYTES)
    {
        return Err(failed("image trop lourde"));
    }
    let mut bytes = Vec::new();
    response
        .into_reader()
        .take(MAX_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| failed("téléchargement interrompu"))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(failed("image trop lourde"));
    }
    Ok(bytes)
}

/// Decodes a picture (PNG, JPEG, WebP, GIF, BMP) within limits, and makes
/// the effect's cover and the page's thumbnail out of it.
pub(crate) fn decode(id: u64, bytes: &[u8]) -> Result<Decoded, String> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .map_err(|e| e.to_string())?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_SIDE);
    limits.max_image_height = Some(MAX_SIDE);
    limits.max_alloc = Some(MAX_ALLOC);
    reader.limits(limits);
    // A few hundred pixels are plenty, for both; the full size picture is
    // freed right away.
    let small = {
        let image = reader.decode().map_err(|e| {
            tracing::info!("cover decode: {e}");
            crate::i18n::t("format d'image non reconnu").to_owned()
        })?;
        if image.width() > 512 || image.height() > 512 {
            image.thumbnail(512, 512)
        } else {
            image
        }
    };
    let rgba = small.into_rgba8();
    let (w, h) = (rgba.width() as usize, rgba.height() as usize);
    let cover = CoverArt::from_rgba(id, w, h, rgba.as_raw())
        .ok_or_else(|| crate::i18n::t("image vide").to_owned())?;
    // The thumbnail: square, without the dark bars of a video.
    let (x0, y0, x1, y1) = tuxrgb_core::cover::content_area(w, h, rgba.as_raw());
    let content = image::DynamicImage::ImageRgba8(rgba)
        .crop_imm(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32)
        .resize_to_fill(THUMBNAIL, THUMBNAIL, image::imageops::FilterType::Triangle)
        .to_rgba8();
    Ok(Decoded {
        id,
        pixels: cover.pixels,
        palette: cover.palette,
        thumbnail: Thumbnail {
            width: content.width(),
            height: content.height(),
            rgba: Arc::new(content.into_raw()),
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(title: &str, playing: bool, art: &str) -> Track {
        Track {
            player: "p".into(),
            title: title.into(),
            artist: String::new(),
            playing,
            art: (!art.is_empty()).then(|| art.into()),
        }
    }

    fn shared(online: bool) -> Shared {
        Shared::new(SharedInputs::default(), online, GRACE, Arc::new(|_| {}))
    }

    fn refused<T>(r: Result<T, CoverStatus>) -> bool {
        matches!(r, Err(CoverStatus::Failed(_)))
    }

    /// A PNG, red on the left, blue on the right.
    fn png() -> Vec<u8> {
        let mut img = image::RgbaImage::new(64, 48);
        for (x, _, p) in img.enumerate_pixels_mut() {
            *p = if x < 32 {
                image::Rgba([230, 20, 30, 255])
            } else {
                image::Rgba([20, 40, 230, 255])
            };
        }
        encode(image::DynamicImage::ImageRgba8(img))
    }

    fn encode(img: image::DynamicImage) -> Vec<u8> {
        let mut out = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut out), image::ImageFormat::Png)
            .unwrap();
        out
    }

    #[cfg(unix)]
    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tuxrgb-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_player_that_plays_last_wins() {
        let a = track("A", true, "https://x/a.jpg");
        let b = track("B", true, "file:///tmp/b.png");
        let c = track("C", false, "file:///tmp/c.png");
        let list = [(&a, 5), (&b, 3), (&c, 9)];
        assert_eq!(
            pick(list.iter().copied()).unwrap().title,
            "A",
            "playing beats paused"
        );
        let d = track("D", false, "");
        let list = [(&c, 9), (&d, 2)];
        assert_eq!(
            pick(list.iter().copied()).unwrap().title,
            "C",
            "nothing plays"
        );
        assert!(pick(std::iter::empty()).is_none());
        // A browser and its desktop integration play the same video: the
        // local picture.
        let web = track("Video", true, "https://i.ytimg.com/vi/x/hqdefault.jpg");
        let local = track("video", true, "file:///tmp/firefox-mpris/x.png");
        let list = [(&web, 7), (&local, 6)];
        assert_eq!(
            pick(list.iter().copied()).unwrap().art.as_deref(),
            Some("file:///tmp/firefox-mpris/x.png")
        );
    }

    #[test]
    fn titles_are_one_line() {
        assert_eq!(one_line("  A\r\n\tB\u{202e} C\u{7} "), "A B C");
        assert_eq!(one_line("\n\u{0}"), "");
        let long = one_line(&"é".repeat(500));
        assert_eq!(long.chars().count(), 161);
        assert!(long.ends_with('…'));
    }

    #[test]
    fn file_addresses_are_decoded() {
        let path = |url: &str| file_path(url);
        assert_eq!(
            path("file:///home/me/My%20Music/cover%C3%A9.jpg").unwrap(),
            PathBuf::from("/home/me/My Music/coveré.jpg")
        );
        assert_eq!(
            path("FILE://localhost/tmp/a.png").unwrap(),
            PathBuf::from("/tmp/a.png")
        );
        assert!(
            path("file://server/share/a.png").is_none(),
            "no remote host"
        );
        assert!(path("file:///tmp/a%00b").is_none(), "no NUL");
        assert!(path("file:///tmp/%zz").is_none());
        assert!(path("file:///tmp/%").is_none());
        assert!(path("file:é").is_none());
    }

    #[test]
    fn data_addresses_and_base64() {
        assert_eq!(base64("aGVsbG8=").unwrap(), b"hello");
        assert_eq!(base64("aGVs\nbG8").unwrap(), b"hello");
        assert!(base64("a*b").is_none());
        assert_eq!(
            data_uri("data:image/png;base64,aGVsbG8=").unwrap(),
            b"hello"
        );
        assert_eq!(data_uri("data:text/plain,a%20b").unwrap(), b"a b");
        assert!(data_uri("data:nocomma").is_none());
    }

    #[test]
    fn plain_http_stays_on_the_local_network() {
        for ip in [
            "127.0.0.1",
            "192.168.1.20",
            "10.0.0.2",
            "172.16.4.1",
            "169.254.1.1",
            "::1",
            "fd12::1",
            "fe80::1",
            "::ffff:192.168.1.1",
        ] {
            assert!(is_local(ip.parse().unwrap()), "{ip}");
        }
        for ip in [
            "8.8.8.8",
            "172.32.0.1",
            "2001:db8::1",
            "::ffff:8.8.8.8",
            "0.0.0.0",
        ] {
            assert!(!is_local(ip.parse().unwrap()), "{ip}");
        }
        assert!(local_addresses("127.0.0.1:80").is_ok());
        assert!(local_addresses("[::1]:80").is_ok());
        assert!(local_addresses("8.8.8.8:80").is_err());
    }

    /// A web server for one request, on this machine.
    fn serve(status: &str, body: Vec<u8>) -> (String, std::thread::JoinHandle<()>) {
        use std::io::Write;
        let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/cover", server.local_addr().unwrap());
        let head = format!(
            "HTTP/1.1 {status}\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let thread = std::thread::spawn(move || {
            let (mut c, _) = server.accept().unwrap();
            let mut request = [0u8; 2048];
            let _ = c.read(&mut request);
            let _ = c.write_all(head.as_bytes());
            let _ = c.write_all(&body);
        });
        (url, thread)
    }

    #[test]
    fn covers_are_downloaded_when_allowed() {
        let (url, server) = serve("200 OK", png());
        // Off: nothing leaves the machine. A web page: not to the local
        // network.
        assert_eq!(
            load(&shared(false), &url, Origin::default()).unwrap_err(),
            CoverStatus::Online
        );
        let page = Origin {
            web: true,
            pid: None,
        };
        assert!(refused(load(&shared(true), &url, page)));
        // A media server of the local network.
        let shared = shared(true);
        let d = load(&shared, &url, Origin::default()).unwrap();
        assert_eq!(d.palette.len(), 2);
        server.join().unwrap();
        // Again: from memory (the server only answers once).
        assert!(Arc::ptr_eq(
            &d,
            &load(&shared, &url, Origin::default()).unwrap()
        ));
        let (missing, server) = serve("404 Not Found", Vec::new());
        assert!(refused(load(&shared, &missing, Origin::default())));
        server.join().unwrap();
        // Plain HTTP never leaves the local network.
        assert!(refused(load(
            &shared,
            "http://8.8.8.8/a.jpg",
            Origin::default()
        )));
    }

    #[test]
    fn addresses_that_are_refused() {
        let shared = shared(true);
        let load = |url: &str| load(&shared, url, Origin::default());
        assert!(refused(load("ftp://x/a.jpg")));
        assert!(refused(load("")));
        assert!(refused(load("file:///nonexistent/a.png")));
        // Never a device, a folder or a pipe.
        assert!(refused(load("file:///dev/zero")));
        assert!(refused(load("file:///proc/self")));
        #[cfg(target_os = "linux")]
        {
            let dir = folder("fifo");
            let fifo = dir.join("pipe");
            let c = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
            // SAFETY: a valid C string.
            assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
            assert!(
                refused(load(&format!("file://{}", fifo.display()))),
                "no wait"
            );
            let _ = std::fs::remove_dir_all(&dir);
        }
    }

    #[test]
    fn pictures_are_decoded_within_limits() {
        let d = decode(7, &png()).unwrap();
        assert_eq!(d.palette.len(), 2, "{:?}", d.palette);
        assert_eq!(
            (d.thumbnail.width, d.thumbnail.height),
            (THUMBNAIL, THUMBNAIL)
        );
        assert_eq!(d.thumbnail.rgba.len(), (THUMBNAIL * THUMBNAIL * 4) as usize);
        // Not a picture, a huge picture: refused, nothing panics.
        assert!(decode(1, b"not a picture").is_err());
        assert!(decode(1, b"").is_err());
        let tall = encode(image::DynamicImage::ImageRgb8(image::RgbImage::new(
            1, 7000,
        )));
        assert!(decode(1, &tall).is_err(), "taller than {MAX_SIDE}");
    }

    /// (Linux: Windows gives the pictures themselves, not addresses.)
    #[cfg(unix)]
    #[test]
    fn a_picture_file_is_read_once() {
        let dir = folder("cover");
        // No extension, as Chromium writes them.
        let path = dir.join("art cover");
        std::fs::write(&path, png()).unwrap();
        let url = format!("file://{}", path.display()).replace(' ', "%20");
        let shared = shared(false);
        let d = load(&shared, &url, Origin::default()).unwrap();
        assert_ne!(d.id, 0);
        assert_eq!(d.id >> 63, 0, "never a stand-in's id");
        assert!(Arc::ptr_eq(
            &d,
            &load(&shared, &url, Origin::default()).unwrap()
        ));
        // Written over: read again.
        std::fs::write(&path, b"not a picture").unwrap();
        assert!(refused(load(&shared, &url, Origin::default())));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A Flatpak player's `/tmp` is its own: found through its instance.
    #[cfg(target_os = "linux")]
    #[test]
    fn pictures_inside_a_sandbox_are_found() {
        let dir = folder("sandbox");
        let (proc, runtime) = (dir.join("proc"), dir.join("run"));
        // The D-Bus proxy (42) and the application (77) of instance 1234.
        std::fs::create_dir_all(proc.join("42/root")).unwrap();
        std::fs::create_dir_all(proc.join("77/root/tmp")).unwrap();
        std::fs::create_dir_all(runtime.join(".flatpak/1234")).unwrap();
        std::fs::write(
            proc.join("42/root/.flatpak-info"),
            "[Application]\nname=org.example.Player\n\n[Instance]\ninstance-id=1234\n",
        )
        .unwrap();
        std::fs::write(
            runtime.join(".flatpak/1234/bwrapinfo.json"),
            r#"{ "child-pid": 77, "ipc-namespace": 4026532 }"#,
        )
        .unwrap();
        assert_eq!(
            sandbox_roots(&proc, Some(&runtime), 42),
            [proc.join("77/root"), proc.join("42/root")]
        );
        // Not a Flatpak: its own view of the files (Snap).
        assert_eq!(
            sandbox_roots(&proc, Some(&runtime), 9),
            [proc.join("9/root")]
        );
        assert_eq!(sandbox_roots(&proc, None, 42), [proc.join("42/root")]);
        // An instance name that is not a number leads nowhere else.
        std::fs::write(proc.join("42/root/.flatpak-info"), "instance-id=../../x\n").unwrap();
        assert_eq!(
            sandbox_roots(&proc, Some(&runtime), 42),
            [proc.join("42/root")]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn publishing_feeds_the_effect_and_the_page() {
        let inputs = SharedInputs::default();
        let seen: Arc<Mutex<Vec<Option<NowPlaying>>>> = Arc::default();
        let shared = Shared::new(inputs.clone(), true, GRACE, {
            let seen = seen.clone();
            Arc::new(move |n| lock(&seen).push(n))
        });
        let picture = |id| {
            Arc::new(Decoded {
                id,
                pixels: vec![[0.5; 3]; 144],
                palette: vec![Rgb::new(1, 2, 3)],
                thumbnail: Thumbnail {
                    width: 1,
                    height: 1,
                    rgba: Arc::new(vec![0; 4]),
                },
            })
        };
        let t = track("Song", true, "file:///x.png");
        shared.publish(Some(&t), Ok(&picture(42)));
        assert_eq!(inputs.latest_cover().unwrap().id, 42);
        // Loading the next picture: the previous one stays on the LEDs.
        shared.publish(Some(&t), Err(CoverStatus::Loading));
        assert_eq!(inputs.latest_cover().unwrap().id, 42);
        // No picture: the desktop colours.
        shared.publish(Some(&t), Err(CoverStatus::Missing));
        assert!(inputs.latest_cover().is_none());
        shared.publish(None, Err(CoverStatus::Missing));
        {
            let seen = lock(&seen);
            assert_eq!(seen.len(), 4);
            assert!(matches!(&seen[0], Some(n) if matches!(n.cover, CoverStatus::Shown { .. })));
            assert!(seen[3].is_none());
        }
        // Stopped: a late thread is not heard.
        shared.close();
        shared.publish(Some(&t), Ok(&picture(43)));
        assert!(inputs.latest_cover().is_none());
        assert_eq!(lock(&seen).len(), 5);
        // The latest pictures are kept, once each.
        for i in 0..10u64 {
            shared.remember(picture(i % 8));
        }
        assert_eq!(lock(&shared.cache).len(), CACHE);
        assert!(shared.cached(1).is_some());
        assert!(shared.cached(3).is_none());
    }

    /// What the players of this session say, as TuxRGB understands it, for
    /// `TUXRGB_WATCH_SECS` seconds:
    /// `cargo test -p tuxrgb what_plays_here -- --ignored --nocapture`.
    #[test]
    #[ignore = "needs a real player"]
    fn what_plays_here() {
        let secs = std::env::var("TUXRGB_WATCH_SECS")
            .ok()
            .and_then(|s| s.parse().ok())
            .unwrap_or(10);
        let online = std::env::var_os("TUXRGB_WATCH_OFFLINE").is_none();
        let started = std::time::Instant::now();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        runtime.block_on(async {
            let watch = MediaWatch::start(
                SharedInputs::default(),
                online,
                Arc::new(move |now| {
                    let t = started.elapsed().as_secs_f32();
                    match now {
                        Some(n) => println!(
                            "{t:5.1} s  {} | {} | {} | {} | {:?}",
                            n.player,
                            n.title,
                            n.artist,
                            if n.playing { "lecture" } else { "pause" },
                            n.cover
                        ),
                        None => println!("{t:5.1} s  rien"),
                    }
                }),
            );
            tokio::time::sleep(Duration::from_secs(secs)).await;
            watch.stop();
        });
    }
}
