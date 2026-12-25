//! Locations and packaging environment.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

#[cfg_attr(windows, allow(dead_code))]
pub const APP_ID: &str = "io.github.tuxrgb.TuxRGB";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[cfg_attr(windows, allow(dead_code))]
pub enum PackageKind {
    AppImage,
    Flatpak,
    /// Installed by a distribution package (`/usr`).
    Native,
    /// Running from a source checkout (`cargo run`).
    Development,
    /// Windows build installed by its setup program.
    #[cfg(windows)]
    WindowsInstaller,
}

impl PackageKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::AppImage => "AppImage",
            Self::Flatpak => "Flatpak",
            Self::Native => "Paquet natif",
            Self::Development => "Développement",
            #[cfg(windows)]
            Self::WindowsInstaller => "Installateur Windows",
        }
    }
}

#[cfg(windows)]
pub fn package_kind() -> PackageKind {
    static KIND: OnceLock<PackageKind> = OnceLock::new();
    *KIND.get_or_init(|| {
        // The installer puts its uninstaller next to tuxrgb.exe.
        let installed = std::env::current_exe()
            .ok()
            .and_then(|p| Some(p.parent()?.join("uninstall.exe").exists()))
            .unwrap_or(false);
        if installed {
            PackageKind::WindowsInstaller
        } else {
            PackageKind::Development
        }
    })
}

#[cfg(not(windows))]
pub fn package_kind() -> PackageKind {
    static KIND: OnceLock<PackageKind> = OnceLock::new();
    *KIND.get_or_init(|| {
        if std::env::var_os("APPIMAGE").is_some() {
            PackageKind::AppImage
        } else if Path::new("/.flatpak-info").exists() {
            PackageKind::Flatpak
        } else if std::env::current_exe()
            .is_ok_and(|p| p.starts_with("/usr") || p.starts_with("/opt"))
        {
            PackageKind::Native
        } else {
            PackageKind::Development
        }
    })
}

pub struct Paths {
    pub config_dir: PathBuf,
    pub config_file: PathBuf,
    /// TOML configuration of TuxRGB ≤ 1.1, migrated to JSON on first start.
    pub legacy_config_file: PathBuf,
    pub onboarding_file: PathBuf,
    pub openrgb_config_dir: PathBuf,
    pub openrgb_log: PathBuf,
    /// TuxRGB's own log (previous run kept as `tuxrgb.log.old`).
    pub app_log: PathBuf,
    /// Present while a window is being created with the GPU renderer: if
    /// TuxRGB dies there (driver crash), the next start uses the software
    /// renderer automatically.
    pub gpu_marker: PathBuf,
    /// The AI effect model once switched on (4.2), decompressed from the
    /// copy built into TuxRGB; absent otherwise.
    pub ai_model: PathBuf,
}

/// A folder of this process among the temporary files (tests, screenshot
/// tour). Those of the processes that are gone are removed.
#[cfg(any(test, target_os = "linux"))]
pub fn temporary(what: &str) -> PathBuf {
    let prefix = format!("tuxrgb-{what}-");
    let folder = std::env::temp_dir();
    #[cfg(target_os = "linux")]
    for e in std::fs::read_dir(&folder).into_iter().flatten().flatten() {
        let name = e.file_name();
        let pid = name.to_str().and_then(|n| n.strip_prefix(&prefix));
        let gone = |p: &str| p.parse::<u32>().is_ok() && !Path::new("/proc").join(p).exists();
        if pid.is_some_and(gone) {
            let _ = std::fs::remove_dir_all(e.path());
        }
    }
    folder.join(format!("{prefix}{}", std::process::id()))
}

pub fn paths() -> &'static Paths {
    static PATHS: OnceLock<Paths> = OnceLock::new();
    PATHS.get_or_init(|| {
        // Tests never touch the real configuration: everything goes to a
        // folder of their own.
        #[cfg(test)]
        let base: Option<directories::BaseDirs> = None;
        #[cfg(not(test))]
        let base = directories::BaseDirs::new();
        #[cfg(test)]
        let home = temporary("tests");
        #[cfg(not(test))]
        let home = std::env::var_os("HOME").map_or_else(|| PathBuf::from("/tmp"), PathBuf::from);
        let config_root = base
            .as_ref()
            .map_or_else(|| home.join(".config"), |b| b.config_dir().to_path_buf());
        // Windows has no "state" directory: logs go to %LOCALAPPDATA%.
        #[cfg(windows)]
        let state_root = base
            .as_ref()
            .map_or_else(std::env::temp_dir, |b| b.data_local_dir().to_path_buf());
        #[cfg(not(windows))]
        let state_root = base
            .as_ref()
            .and_then(|b| b.state_dir().map(Path::to_path_buf))
            .unwrap_or_else(|| home.join(".local/state"));
        let config_dir = config_root.join("tuxrgb");
        let state_dir = state_root.join("tuxrgb");
        let data_dir = base
            .as_ref()
            .map_or_else(
                || home.join(".local/share"),
                |b| b.data_local_dir().to_path_buf(),
            )
            .join("tuxrgb");
        Paths {
            config_file: config_dir.join("config.json"),
            legacy_config_file: config_dir.join("config.toml"),
            onboarding_file: config_dir.join("onboarding.toml"),
            openrgb_config_dir: config_dir.join("openrgb"),
            openrgb_log: state_dir.join("openrgb-server.log"),
            app_log: state_dir.join("tuxrgb.log"),
            gpu_marker: state_dir.join("gpu-window.marker"),
            ai_model: data_dir.join("ai").join("effect-model.txai"),
            config_dir,
        }
    })
}

/// Writes through a temporary file, flushed to disk, then renames: after a
/// crash or a power cut the file is either the old or the new version,
/// never empty or torn.
///
/// Only the user can read it: the settings hold the pairing codes of the
/// network lights. A file that is a link (settings kept in a "dotfiles"
/// folder) stays one: what it points to is written.
pub fn write_atomic(path: &Path, content: &str) -> std::io::Result<()> {
    use std::io::Write;
    #[cfg(unix)]
    let real = std::fs::canonicalize(path);
    #[cfg(unix)]
    let path = real.as_deref().unwrap_or(path);
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&tmp)?;
    file.write_all(content.as_bytes())?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&tmp, path)?;
    // The rename itself reaches the disk with the directory (best effort).
    if let Some(dir) = path.parent()
        && let Ok(d) = std::fs::File::open(dir)
    {
        let _ = d.sync_all();
    }
    Ok(())
}

/// TuxRGB's log. Once it is long (something that fails again and again for
/// weeks), it becomes the previous one, `.log.old`, and starts again.
pub struct LogFile {
    path: PathBuf,
    file: std::fs::File,
    written: u64,
    limit: u64,
}

impl LogFile {
    /// Starts the log of this session; the last one is kept beside it.
    pub fn create(path: &Path) -> std::io::Result<Self> {
        let _ = std::fs::rename(path, path.with_extension("log.old"));
        Ok(Self {
            path: path.to_owned(),
            file: std::fs::File::create(path)?,
            written: 0,
            limit: 4 << 20,
        })
    }
}

impl std::io::Write for LogFile {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if self.written >= self.limit
            && let Ok(next) = Self::create(&self.path)
        {
            let limit = self.limit;
            *self = Self { limit, ..next };
        }
        let n = self.file.write(buf)?;
        self.written += n as u64;
        Ok(n)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.file.flush()
    }
}

/// A file write handed to the [`writer`] thread.
struct WriteJob {
    path: PathBuf,
    content: String,
    done: Option<std::sync::mpsc::Sender<std::io::Result<()>>>,
}

/// One thread writes the files queued by [`write_later`] and [`write_now`],
/// strictly in order: the interface never waits for the disk (the flush to
/// disk can take a while on a busy or slow drive), and an older version can
/// never overwrite a newer one.
fn writer() -> Option<std::sync::mpsc::Sender<WriteJob>> {
    use std::sync::Mutex;
    static WRITER: OnceLock<Option<Mutex<std::sync::mpsc::Sender<WriteJob>>>> = OnceLock::new();
    WRITER
        .get_or_init(|| {
            let (tx, rx) = std::sync::mpsc::channel::<WriteJob>();
            std::thread::Builder::new()
                .name("tuxrgb-writer".into())
                .spawn(move || {
                    for job in rx {
                        let result = write_atomic(&job.path, &job.content);
                        if let Err(e) = &result {
                            tracing::warn!("cannot write {}: {e}", job.path.display());
                        }
                        if let Some(done) = job.done {
                            let _ = done.send(result);
                        }
                    }
                })
                .ok()
                .map(|_| Mutex::new(tx))
        })
        .as_ref()
        .and_then(|m| m.lock().ok().map(|tx| tx.clone()))
}

/// Queues `content` for `path` and returns at once.
pub fn write_later(path: PathBuf, content: String) {
    match writer() {
        Some(tx) => {
            if let Err(e) = tx.send(WriteJob {
                path,
                content,
                done: None,
            }) {
                let job = e.0;
                let _ = write_atomic(&job.path, &job.content);
            }
        }
        None => {
            let _ = write_atomic(&path, &content);
        }
    }
}

/// Writes `content` to `path` after everything queued before it, and waits
/// for the result (at most `timeout`): quitting, shutdown.
pub fn write_now(path: PathBuf, content: String, timeout: Duration) -> std::io::Result<()> {
    let Some(tx) = writer() else {
        return write_atomic(&path, &content);
    };
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    if let Err(e) = tx.send(WriteJob {
        path,
        content,
        done: Some(done_tx),
    }) {
        let job = e.0;
        return write_atomic(&job.path, &job.content);
    }
    done_rx
        .recv_timeout(timeout)
        .unwrap_or_else(|_| Err(std::io::Error::other("disk too slow, write still pending")))
}

/// A Vulkan driver is installed: an ICD manifest in one of the places the
/// Vulkan loader reads (or drivers given by its environment variables).
#[cfg(target_os = "linux")]
pub fn vulkan_driver_present() -> bool {
    if ["VK_ICD_FILENAMES", "VK_DRIVER_FILES", "VK_ADD_DRIVER_FILES"]
        .iter()
        .any(|v| std::env::var_os(v).is_some_and(|s| !s.is_empty()))
    {
        return true;
    }
    let mut dirs: Vec<PathBuf> = vec![
        "/etc/vulkan/icd.d".into(),
        "/usr/local/share/vulkan/icd.d".into(),
        "/usr/share/vulkan/icd.d".into(),
        // Flatpak: the GL extension of the runtime.
        "/usr/lib/x86_64-linux-gnu/GL/vulkan/icd.d".into(),
        "/usr/lib/aarch64-linux-gnu/GL/vulkan/icd.d".into(),
    ];
    if let Some(xdg) = std::env::var_os("XDG_DATA_DIRS") {
        dirs.extend(std::env::split_paths(&xdg).map(|d| d.join("vulkan/icd.d")));
    }
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_DIRS") {
        dirs.extend(std::env::split_paths(&xdg).map(|d| d.join("vulkan/icd.d")));
    }
    dirs.iter().any(|d| {
        std::fs::read_dir(d).is_ok_and(|entries| {
            entries
                .flatten()
                .any(|e| e.path().extension().is_some_and(|x| x == "json"))
        })
    })
}

/// Vulkan drivers (loader globs on their manifest names) for GPUs this
/// computer does not have, from the PCI vendors of `/sys/class/drm`.
/// `None` when nothing is known for sure (no GPU listed, an unknown
/// vendor, drivers chosen through the environment, or
/// `TUXRGB_ALL_VULKAN_DRIVERS`): the loader then loads them all, as before.
#[cfg(target_os = "linux")]
pub fn unused_vulkan_drivers() -> Option<String> {
    const AMD: u32 = 0x1002;
    const INTEL: u32 = 0x8086;
    const NVIDIA: u32 = 0x10de;
    const VIRTIO: u32 = 0x1af4;
    if [
        "VK_ICD_FILENAMES",
        "VK_DRIVER_FILES",
        "VK_ADD_DRIVER_FILES",
        "VK_LOADER_DRIVERS_SELECT",
        "VK_LOADER_DRIVERS_DISABLE",
        "TUXRGB_ALL_VULKAN_DRIVERS",
    ]
    .iter()
    .any(|v| std::env::var_os(v).is_some())
    {
        return None;
    }
    let mut vendors = std::collections::BTreeSet::new();
    for entry in std::fs::read_dir("/sys/class/drm").ok()?.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with("card") || name.contains('-') {
            continue;
        }
        let id = std::fs::read_to_string(entry.path().join("device/vendor")).ok()?;
        vendors.insert(u32::from_str_radix(id.trim().trim_start_matches("0x"), 16).ok()?);
    }
    // Only GPUs we know the drivers of: anything else, leave it all.
    if vendors.is_empty()
        || vendors
            .iter()
            .any(|v| ![AMD, INTEL, NVIDIA, VIRTIO].contains(v))
    {
        return None;
    }
    let mut off: Vec<&str> = vec![
        "*asahi*",
        "*gfxstream*",
        "*dzn*",
        "*panfrost*",
        "*freedreno*",
        "*broadcom*",
        "*powervr*",
    ];
    if !vendors.contains(&AMD) {
        off.push("*radeon*");
    }
    if !vendors.contains(&INTEL) {
        off.push("*intel*");
    }
    if !vendors.contains(&NVIDIA) {
        off.push("*nouveau*");
    }
    if !vendors.contains(&VIRTIO) {
        off.push("*virtio*");
    }
    // A real GPU is there: no software renderer (lavapipe) next to it.
    if vendors.iter().any(|v| *v != VIRTIO) {
        off.push("*lvp*");
    }
    Some(off.join(","))
}

/// `LD_LIBRARY_PATH` without the directory packaging/appimage/AppRun adds to
/// it on a system without PipeWire; `None` when it is not there.
#[cfg(target_os = "linux")]
pub fn without_lent_library(
    path: &std::ffi::OsStr,
    appdir: &std::ffi::OsStr,
) -> Option<std::ffi::OsString> {
    let lent = Path::new(appdir).join("usr/lib/tuxrgb/fallback");
    if !std::env::split_paths(path).any(|p| p == lent) {
        return None;
    }
    std::env::join_paths(std::env::split_paths(path).filter(|p| *p != lent)).ok()
}

/// Opens a URL with the desktop's handler (the default browser on Windows).
#[cfg(windows)]
pub fn open_url(url: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
    use windows::core::{HSTRING, w};
    let url = HSTRING::from(url);
    // SAFETY: strings valid for the call.
    unsafe {
        ShellExecuteW(None, w!("open"), &url, None, None, SW_SHOWNORMAL);
    }
}

/// Opens a URL with the desktop's handler (portal-aware inside Flatpak).
#[cfg(not(windows))]
pub fn open_url(url: &str) {
    let _ = std::process::Command::new("xdg-open")
        .arg(url)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_os = "linux")]
    fn the_lent_library_is_not_handed_on() {
        let w = |path: &str| {
            without_lent_library(path.as_ref(), "/tmp/.mount_Tux".as_ref())
                .map(|p| p.into_string().unwrap())
        };
        let lent = "/tmp/.mount_Tux/usr/lib/tuxrgb/fallback";
        assert_eq!(w(lent).as_deref(), Some(""));
        assert_eq!(w(&format!("{lent}:/opt/lib")).as_deref(), Some("/opt/lib"));
        // Nothing of ours in it: left as it is.
        assert_eq!(w("/opt/lib:/usr/local/lib"), None);
        assert_eq!(w(""), None);
    }

    #[test]
    fn queued_writes_land_in_order_and_flush_on_demand() {
        let dir = std::env::temp_dir().join(format!("tuxrgb-writer-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let file = dir.join("config.json");
        for i in 0..50 {
            write_later(file.clone(), format!("version {i}"));
        }
        write_now(file.clone(), "final".into(), Duration::from_secs(5)).expect("written");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "final");
        assert!(!file.with_extension("tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_log_never_grows_without_end() {
        use std::io::Write;
        let dir = std::env::temp_dir().join(format!("tuxrgb-applog-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("tuxrgb.log");
        std::fs::write(&path, "last session").unwrap();
        let mut log = LogFile::create(&path).unwrap();
        log.limit = 1000;
        assert_eq!(
            std::fs::read_to_string(dir.join("tuxrgb.log.old")).unwrap(),
            "last session"
        );
        for i in 0..500 {
            writeln!(log, "line {i:04}").unwrap();
        }
        let now = std::fs::read_to_string(&path).unwrap();
        let old = std::fs::read_to_string(dir.join("tuxrgb.log.old")).unwrap();
        assert!(
            now.len() <= 1010 && old.len() <= 1010,
            "{} {}",
            now.len(),
            old.len()
        );
        assert!(now.ends_with("line 0499\n"));
        // Nothing lost between the two.
        let last_old: usize = old.lines().last().unwrap()[5..].parse().unwrap();
        let first_now: usize = now.lines().next().unwrap()[5..].parse().unwrap();
        assert_eq!(first_now, last_old + 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_linked_settings_file_stays_a_link_and_private() {
        use std::os::unix::fs::PermissionsExt;
        let dir = std::env::temp_dir().join(format!("tuxrgb-link-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let dotfiles = dir.join("dotfiles");
        std::fs::create_dir_all(&dotfiles).unwrap();
        let (kept, link) = (dotfiles.join("config.json"), dir.join("config.json"));
        std::fs::write(&kept, "old").unwrap();
        std::os::unix::fs::symlink(&kept, &link).unwrap();
        write_atomic(&link, "new").unwrap();
        assert!(link.symlink_metadata().unwrap().is_symlink());
        assert_eq!(std::fs::read_to_string(&kept).unwrap(), "new");
        let mode = std::fs::metadata(&kept).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600, "pairing codes: for the user only");
        // A plain file, in a folder that is not there yet.
        let plain = dir.join("a/b/c.json");
        write_atomic(&plain, "é").unwrap();
        assert_eq!(std::fs::read_to_string(&plain).unwrap(), "é");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
