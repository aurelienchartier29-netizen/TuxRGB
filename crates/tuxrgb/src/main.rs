//! TuxRGB – RGB lighting control for Linux.
//!
//! 100 % Rust application (iced 0.14, native Wayland), Material 3 Expressive
//! interface themed from the desktop accent colour (KDE, GNOME, COSMIC), in
//! French or English, with the OpenRGB hardware engine embedded as a
//! private SDK server.
//!
//! Linux is the reference platform. The Windows build compiles the
//! same interface and engine, with the system services of `win/` (WASAPI,
//! Win32 tray, power events, registry accent) in place of the Linux ones.

// Windows: a GUI program, no console window.
#![cfg_attr(windows, windows_subsystem = "windows")]

#[macro_use]
mod i18n;
mod ai;
mod app;
#[cfg_attr(windows, path = "win/autostart.rs")]
mod autostart;
#[cfg(target_os = "linux")]
mod comeback;
mod config;
// Windows: the page is not offered yet, the types are kept.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod controllers;
mod credits;
mod desktop;
mod displays;
mod fans;
#[cfg_attr(windows, path = "win/instance.rs")]
mod instance;
#[cfg_attr(windows, path = "win/integration.rs")]
mod integration;
mod media;
mod memory;
#[cfg(test)]
mod monkey;
#[cfg(target_os = "linux")]
mod mount;
mod openrgb_fetch;
mod paths;
mod privileges;
mod reboot;
#[cfg(target_os = "linux")]
mod screen_watch;
mod services;
mod theme;
mod tour;
#[cfg_attr(windows, path = "win/tray.rs")]
mod tray;
mod ui;
mod update;
mod whats_new;
#[cfg(windows)]
mod win;

use std::sync::OnceLock;

#[derive(Debug, Default, Clone)]
pub struct Args {
    /// Start in the tray without opening a window (autostart).
    pub minimized: bool,
    /// Reset hardware access state and show the setup wizard.
    pub reset_access: bool,
    pub software_render: bool,
    /// Developer tool: save a PNG of every page into this directory, then exit.
    pub screenshot_tour: Option<std::path::PathBuf>,
    /// Windows: started by the administrator-mode scheduled task.
    #[cfg(windows)]
    pub elevated_handoff: bool,
    /// Windows: never hand over to administrator mode (troubleshooting).
    #[cfg(windows)]
    pub no_admin: bool,
}

static ARGS: OnceLock<Args> = OnceLock::new();

pub fn args() -> &'static Args {
    ARGS.get_or_init(Args::default)
}

#[cfg(not(windows))]
const HELP: &str = "TuxRGB – éclairage RGB pour Linux (Wayland)

Utilisation : tuxrgb [OPTIONS]

  --minimized          Démarrer dans la zone de notification, sans fenêtre
  --reset-hardware     Relancer l'assistant d'accès matériel au démarrage
  --software-render    Forcer le rendu logiciel (tiny-skia)
  --screenshot-tour D  (développeurs) Capturer chaque page en PNG dans D puis quitter
  --version            Afficher la version
  -h, --help           Afficher cette aide

Variables utiles :
  TUXRGB_OPENRGB=/chemin/openrgb   Utiliser un autre binaire OpenRGB
  RUST_LOG=tuxrgb=debug            Journalisation détaillée
";

#[cfg(not(windows))]
const HELP_EN: &str = "TuxRGB – RGB lighting for Linux (Wayland)

Usage: tuxrgb [OPTIONS]

  --minimized          Start in the system tray, without a window
  --reset-hardware     Run the hardware access wizard again at start-up
  --software-render    Force software rendering (tiny-skia)
  --screenshot-tour D  (developers) Save every page as PNG into D, then quit
  --version            Print the version
  -h, --help           Print this help

Useful variables:
  TUXRGB_OPENRGB=/path/openrgb     Use another OpenRGB binary
  RUST_LOG=tuxrgb=debug            Verbose logging
";

#[cfg(windows)]
const HELP: &str = "TuxRGB – éclairage RGB pour Windows

Utilisation : tuxrgb.exe [OPTIONS]

  --minimized          Démarrer dans la zone de notification, sans fenêtre
  --reset-hardware     Relancer l'assistant d'accès matériel au démarrage
  --software-render    Forcer le rendu logiciel (tiny-skia)
  --no-admin           Ne pas passer en mode administrateur
  --screenshot-tour D  (développeurs) Capturer chaque page en PNG dans D puis quitter
  --version            Afficher la version
  -h, --help           Afficher cette aide

Variables utiles :
  TUXRGB_OPENRGB=C:\\chemin\\OpenRGB.exe   Utiliser un autre OpenRGB
  RUST_LOG=tuxrgb=debug                    Journalisation détaillée
";

#[cfg(windows)]
const HELP_EN: &str = "TuxRGB – RGB lighting for Windows

Usage: tuxrgb.exe [OPTIONS]

  --minimized          Start in the system tray, without a window
  --reset-hardware     Run the hardware access wizard again at start-up
  --software-render    Force software rendering (tiny-skia)
  --no-admin           Never switch to administrator mode
  --screenshot-tour D  (developers) Save every page as PNG into D, then quit
  --version            Print the version
  -h, --help           Print this help

Useful variables:
  TUXRGB_OPENRGB=C:\\path\\OpenRGB.exe     Use another OpenRGB
  RUST_LOG=tuxrgb=debug                    Verbose logging
";

/// Version shown by `--version`, the window title and « À propos ».
pub fn version_label() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn parse_args() -> Option<Args> {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(arg) = it.next() {
        match arg.as_str() {
            "--screenshot-tour" => a.screenshot_tour = it.next().map(Into::into),
            "--minimized" | "--tray" => a.minimized = true,
            "--reset-hardware" | "--reset-permissions" => a.reset_access = true,
            "--software-render" => a.software_render = true,
            #[cfg(windows)]
            "--elevated-handoff" => a.elevated_handoff = true,
            #[cfg(windows)]
            "--no-admin" => a.no_admin = true,
            "--version" | "-V" => {
                #[cfg(windows)]
                win::attach_parent_console();
                #[cfg(windows)]
                println!("TuxRGB {} ({})", version_label(), win::EDITION);
                #[cfg(not(windows))]
                println!("TuxRGB {}", version_label());
                return None;
            }
            "-h" | "--help" => {
                #[cfg(windows)]
                win::attach_parent_console();
                match tuxrgb_core::i18n::system_language() {
                    tuxrgb_core::i18n::Lang::Fr => print!("{HELP}"),
                    _ => print!("{HELP_EN}"),
                }
                return None;
            }
            other => eprintln!(
                "{}",
                crate::i18n::trf!("option inconnue ignorée : {}", other)
            ),
        }
    }
    Some(a)
}

/// Must run before any thread exists (environment is process-global).
fn configure_environment(args: &Args) {
    let config = config::Config::load_initial();
    tuxrgb_core::i18n::set_language(config.language.resolve());
    // SAFETY: called at the very start of `main`, single-threaded.
    unsafe {
        // Native Wayland only: never fall back to X11 / XWayland.
        #[cfg(target_os = "linux")]
        {
            if std::env::var_os("WAYLAND_DISPLAY").is_some() {
                std::env::remove_var("DISPLAY");
            }
            std::env::set_var("WINIT_UNIX_BACKEND", "wayland");
        }
        // The copy of the PipeWire library that AppRun lends to a system
        // without PipeWire is loaded by now: the programs TuxRGB starts
        // (browser, tools…) must not see it.
        #[cfg(target_os = "linux")]
        if let (Some(path), Some(appdir)) = (
            std::env::var_os("LD_LIBRARY_PATH"),
            std::env::var_os("APPDIR"),
        ) && let Some(rest) = paths::without_lent_library(&path, &appdir)
        {
            if rest.is_empty() {
                std::env::remove_var("LD_LIBRARY_PATH");
            } else {
                std::env::set_var("LD_LIBRARY_PATH", rest);
            }
        }
        // Vulkan alone when the system has a Vulkan driver (4.0): wgpu
        // otherwise also starts OpenGL (EGL, Mesa's gallium, its compiler)
        // just to list its adapters, about 17 MB of memory and five
        // threads kept for the whole life of the process, even in the tray.
        // Without Vulkan, everything as before (and the software fallback).
        #[cfg(target_os = "linux")]
        if std::env::var_os("WGPU_BACKEND").is_none() && paths::vulkan_driver_present() {
            std::env::set_var("WGPU_BACKEND", "vulkan");
            // And only the Vulkan drivers of the GPUs present: the loader
            // otherwise loads every Mesa driver installed (Intel, Nouveau,
            // Asahi, VirtIO…, and lavapipe with its LLVM) and keeps them.
            if let Some(disable) = paths::unused_vulkan_drivers() {
                std::env::set_var("VK_LOADER_DRIVERS_DISABLE", disable);
            }
        }
        // Low-power GPU by default (iced defaults to the discrete GPU).
        if std::env::var_os("WGPU_POWER_PREF").is_none() {
            let pref = match config.renderer {
                config::RendererPref::GpuHighPerformance => "high",
                _ => "low",
            };
            std::env::set_var("WGPU_POWER_PREF", pref);
        }
        if args.software_render || config.renderer == config::RendererPref::Software {
            std::env::set_var("ICED_BACKEND", "tiny-skia");
        } else if paths::paths().gpu_marker.exists() {
            // The previous start died while creating its window with the
            // GPU renderer (driver crash): fall back to software rendering.
            std::env::set_var("ICED_BACKEND", "tiny-skia");
            std::env::set_var("TUXRGB_GPU_FALLBACK", "1");
            let _ = std::fs::remove_file(&paths::paths().gpu_marker);
        }
    }
}

/// Logs to stderr and to `~/.local/state/tuxrgb/tuxrgb.log` (the previous
/// run is kept as `tuxrgb.log.old`), and records panics there: a launch
/// that fails from the application menu leaves a trace.
fn init_logging() {
    use tracing_subscriber::fmt::writer::MakeWriterExt;
    let filter = || {
        tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
            "warn,tuxrgb=info,tuxrgb_openrgb=info,tuxrgb_capture=info,tuxrgb_core=info".into()
        })
    };
    let log = &paths::paths().app_log;
    let file = log.parent().and_then(|dir| {
        std::fs::create_dir_all(dir).ok()?;
        paths::LogFile::create(log).ok()
    });
    // Next to the log itself, a layer that reads which alpha mode iced
    // chose for the window (rounded corners, see `ui::corners`).
    use tracing_subscriber::prelude::*;
    match file {
        Some(f) => tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_target(false)
                    .with_ansi(false)
                    .with_writer(std::io::stderr.and(std::sync::Mutex::new(f)))
                    .with_filter(filter()),
            )
            .with(ui::corners::AlphaWatch.with_filter(ui::corners::alpha_watch_filter()))
            .init(),
        None => tracing_subscriber::registry()
            .with(
                tracing_subscriber::fmt::layer()
                    .with_target(false)
                    .with_filter(filter()),
            )
            .with(ui::corners::AlphaWatch.with_filter(ui::corners::alpha_watch_filter()))
            .init(),
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        tracing::error!(
            "panic in thread {}: {info}\n{}",
            thread.name().unwrap_or("?"),
            std::backtrace::Backtrace::force_capture()
        );
        default_hook(info);
    }));
}

/// A Wayland compositor socket is reachable.
#[cfg(target_os = "linux")]
fn wayland_available() -> bool {
    comeback::wayland_socket().is_some_and(|s| s.exists())
}

/// Below normal priority for the whole process (`TUXRGB_NORMAL_PRIORITY=1`
/// to keep it normal): when the machine is busy, a game's threads run
/// before TuxRGB's. Nothing changes on an idle machine.
fn lower_priority() {
    if std::env::var_os("TUXRGB_NORMAL_PRIORITY").is_some() {
        return;
    }
    // Linux: nice 5 for this thread, inherited by every thread started
    // from it afterwards (the niceness is per thread on Linux).
    #[cfg(unix)]
    // SAFETY: plain system call on the calling thread.
    unsafe {
        if libc::setpriority(libc::PRIO_PROCESS, 0, 5) != 0 {
            tracing::debug!("setpriority: {}", std::io::Error::last_os_error());
        }
    }
    #[cfg(windows)]
    // SAFETY: the pseudo-handle of the current process.
    unsafe {
        use windows::Win32::System::Threading::{
            BELOW_NORMAL_PRIORITY_CLASS, GetCurrentProcess, SetPriorityClass,
        };
        let _ = SetPriorityClass(GetCurrentProcess(), BELOW_NORMAL_PRIORITY_CLASS);
    }
}

fn main() -> iced::Result {
    // Before any thread exists (see `memory`).
    memory::init();
    // Windows: `tuxrgb.exe --windows-setup <action> [report]`, started with
    // the UAC prompt (or by the installer) – no interface, no instance.
    #[cfg(windows)]
    {
        let argv: Vec<String> = std::env::args().collect();
        if argv.get(1).map(String::as_str) == Some("--fan-guard")
            && let (Some(pid), Some(file)) = (argv.get(2), argv.get(3))
        {
            std::process::exit(fans::windows::guard_main(pid, std::path::Path::new(file)));
        }
        if argv.get(1).map(String::as_str) == Some("--fetch-openrgb")
            && let Some(dest) = argv.get(2)
        {
            std::process::exit(openrgb_fetch::main(std::path::Path::new(dest)));
        }
        if argv.get(1).map(String::as_str) == Some("--windows-setup") {
            let action = argv.get(2).map(String::as_str).unwrap_or("status");
            let report = argv.get(3).map(std::path::Path::new);
            std::process::exit(win::elevation::setup_main(action, report));
        }
    }
    #[cfg_attr(not(windows), allow(unused_mut))]
    let Some(mut args) = parse_args() else {
        return Ok(());
    };
    // The game first (4.0.1): TuxRGB runs below normal priority, its
    // OpenRGB server lower still (see `tuxrgb_openrgb::server`). Set before
    // any thread starts: they all inherit it.
    lower_priority();
    // Started by the administrator-mode task: what the launch that handed
    // over was asked for.
    #[cfg(windows)]
    if args.elevated_handoff
        && let Some(req) = win::elevation::take_handoff()
    {
        args.minimized |= req.minimized;
        args.reset_access |= req.reset_hardware;
    }
    configure_environment(&args);
    let _ = ARGS.set(args);

    // Single instance: a second launch brings the running TuxRGB forward
    // (decided before logging so it never truncates the running one's log).
    if crate::args().screenshot_tour.is_none() {
        let request = instance::ActivateRequest {
            reset_hardware: crate::args().reset_access,
            minimized: crate::args().minimized,
        };
        #[cfg(windows)]
        let role = instance::claim_with(request.clone(), crate::args().elevated_handoff);
        #[cfg(not(windows))]
        let role = instance::claim(request);
        if let instance::Role::Secondary = role {
            if crate::args().minimized {
                println!("{}", i18n::t("TuxRGB est déjà lancé."));
            } else {
                println!(
                    "{}",
                    i18n::t("TuxRGB est déjà lancé : sa fenêtre est affichée.")
                );
            }
            return Ok(());
        }
        // Windows, administrator mode configured: this normal launch hands
        // over to the elevated instance (scheduled task, no prompt).
        #[cfg(windows)]
        if !crate::args().elevated_handoff
            && !crate::args().no_admin
            && win::elevation::hand_over(&request)
        {
            return Ok(());
        }
    }

    init_logging();
    // Administrator rights: OpenRGB is only ever started from Program
    // Files (see `locate::restrict_to`).
    #[cfg(windows)]
    if win::elevation::is_elevated() {
        tuxrgb_openrgb::locate::restrict_to(win::elevation::protected_dirs());
    }
    #[cfg(windows)]
    tracing::info!(
        version = version_label(),
        build = win::EDITION,
        package = paths::package_kind().label(),
        os = win::os_name(),
        elevated = win::elevation::is_elevated(),
        renderer = std::env::var("ICED_BACKEND").unwrap_or_else(|_| "wgpu".into()),
        language = tuxrgb_core::i18n::language().code(),
        "TuxRGB starting"
    );
    #[cfg(not(windows))]
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        package = paths::package_kind().label(),
        desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default(),
        session = std::env::var("XDG_SESSION_TYPE").unwrap_or_default(),
        renderer = std::env::var("ICED_BACKEND").unwrap_or_else(|_| "wgpu".into()),
        distro = desktop::session().distro.as_str(),
        language = tuxrgb_core::i18n::language().code(),
        "TuxRGB starting"
    );
    #[cfg(target_os = "linux")]
    if !wayland_available() {
        // Native Wayland only: an X11 session cannot open the window.
        let msg = i18n::t(
            "Session X11 non prise en charge : TuxRGB est une application Wayland native. Ouvrez une session Wayland (Plasma, GNOME, COSMIC…) pour utiliser TuxRGB.",
        );
        tracing::error!("no Wayland compositor: {msg}");
        eprintln!("TuxRGB : {msg}");
        let _ = std::process::Command::new("notify-send")
            .args([
                "--app-name=TuxRGB",
                "--icon=io.github.tuxrgb.TuxRGB",
                "TuxRGB",
                msg,
            ])
            .status();
        std::process::exit(1);
    }

    // Windows: the generic font families must name fonts Windows has.
    #[cfg(windows)]
    win::configure_fonts();

    #[cfg(target_os = "linux")]
    comeback::listen();
    let result = iced::daemon(app::App::boot, app::App::update, app::App::view)
        .executor::<memory::Executor>()
        .title(app::App::title)
        .theme(app::App::theme)
        .subscription(app::App::subscription)
        .font(include_bytes!("../assets/fonts/TuxRGBSymbols.ttf").as_slice())
        .font(include_bytes!("../assets/fonts/TuxRGBSymbolsFill.ttf").as_slice())
        .antialiasing(true)
        .run();
    // However the window ended – "Quitter", or a compositor that went away
    // before TuxRGB was told to stop (a logout or a shutdown can stop it
    // first) – the LEDs are turned off and the OpenRGB server stopped
    // before the process exits (see `tuxrgb_openrgb::bridge::run`).
    if let Err(e) = &result {
        tracing::warn!("window event loop ended: {e}");
    }
    if !tuxrgb_openrgb::bridge::wait_stopped(std::time::Duration::from_secs(5)) {
        tracing::warn!("the OpenRGB bridge did not stop in time");
    }
    #[cfg(target_os = "linux")]
    comeback::with_the_desktop();
    result
}
