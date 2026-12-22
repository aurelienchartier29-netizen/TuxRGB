//! Runs `tuxrgb-helper` with administrator rights through Polkit.

use crate::paths::{APP_ID, PackageKind, package_kind};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::io::AsyncWriteExt;
use tokio::process::Command;

const HELPER: &str = "tuxrgb-helper";

#[derive(Clone, Debug, PartialEq)]
pub struct HelperReport {
    pub steps: Vec<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum HelperError {
    /// The user closed the Polkit dialog or typed a wrong password.
    Cancelled,
    /// No `pkexec` / `flatpak-spawn` on this system.
    NoPolkit,
    /// Nothing asks for the password in this session (Sway, Hyprland, niri
    /// without an agent): pkexec gives up at once.
    NoAgent,
    NotFound,
    /// The change cannot be made automatically here; the text says how.
    Manual(String),
    Failed(String),
}

impl std::fmt::Display for HelperError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Cancelled => f.write_str(crate::i18n::t("authentification annulée")),
            Self::NoPolkit => f.write_str(crate::i18n::t(
                "pkexec (Polkit) est introuvable sur ce système",
            )),
            Self::NoAgent => f.write_str(crate::i18n::t(
                "aucune fenêtre de mot de passe (agent Polkit) n'est lancée dans cette session",
            )),
            Self::NotFound => f.write_str(crate::i18n::t(
                "le programme d'aide tuxrgb-helper est introuvable",
            )),
            Self::Manual(m) | Self::Failed(m) => f.write_str(m),
        }
    }
}

/// Where the helper ships, by packaging format.
fn helper_source() -> Option<PathBuf> {
    let mut candidates = Vec::new();
    if let Some(appdir) = std::env::var_os("APPDIR") {
        candidates.push(Path::new(&appdir).join("usr/libexec/tuxrgb").join(HELPER));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        candidates.push(dir.join("../libexec/tuxrgb").join(HELPER));
        candidates.push(dir.join(HELPER));
    }
    candidates.push(PathBuf::from("/app/libexec/tuxrgb").join(HELPER));
    candidates.push(PathBuf::from("/usr/libexec/tuxrgb").join(HELPER));
    candidates.into_iter().find(|p| p.is_file())
}

/// Copies the helper where root (or the host, for Flatpak) can execute it.
///
/// * AppImage: the image is a FUSE mount that root cannot read, so the
///   helper is staged in `$XDG_RUNTIME_DIR/tuxrgb/` (mode 0700).
/// * Flatpak: `$XDG_RUNTIME_DIR/app/<app-id>/` is shared with the host at the
///   same path, so the host's pkexec can run it.
///
/// Hardening: the directory must be a real directory owned by the user
/// (no symlink planted in its place), the copy gets a fresh unique name
/// created with O_EXCL (never follows a link), read-only and executable by
/// the user only (0500), its content is checked against the bundled helper,
/// and it is deleted as soon as pkexec returns.
fn stage_helper(src: &Path) -> Result<PathBuf, HelperError> {
    use std::io::Write;
    use std::os::unix::fs::{MetadataExt, OpenOptionsExt};
    let fail = |e: std::io::Error| HelperError::Failed(e.to_string());
    let runtime = std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = if package_kind() == PackageKind::Flatpak {
        runtime.join("app").join(APP_ID)
    } else {
        runtime.join("tuxrgb")
    };
    std::fs::create_dir_all(&dir).map_err(fail)?;
    let meta = std::fs::symlink_metadata(&dir).map_err(fail)?;
    let uid = unsafe { libc::geteuid() };
    if !meta.is_dir() || meta.uid() != uid {
        return Err(HelperError::Failed(crate::i18n::trf!(
            "dossier de préparation suspect : {}",
            dir.display()
        )));
    }
    let _ = std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700));
    // Leftovers of an interrupted run.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for e in entries.flatten() {
            if e.file_name()
                .to_string_lossy()
                .starts_with("tuxrgb-helper-")
            {
                let _ = std::fs::remove_file(e.path());
            }
        }
    }
    let bytes = std::fs::read(src).map_err(fail)?;
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    let dst = dir.join(format!("tuxrgb-helper-{}-{nonce:x}", std::process::id()));
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o500)
            .open(&dst)
            .map_err(fail)?;
        f.write_all(&bytes).map_err(fail)?;
        f.sync_all().map_err(fail)?;
    }
    if std::fs::read(&dst).map_err(fail)? != bytes {
        let _ = std::fs::remove_file(&dst);
        return Err(HelperError::Failed(
            crate::i18n::t("copie du programme d'aide altérée").into(),
        ));
    }
    Ok(dst)
}

fn helper_path() -> Result<PathBuf, HelperError> {
    let src = helper_source().ok_or(HelperError::NotFound)?;
    // Installed under /usr: run in place so the dedicated Polkit action
    // (io.github.tuxrgb.TuxRGB.policy) applies.
    if src.starts_with("/usr/") && package_kind() == PackageKind::Native {
        return Ok(src);
    }
    stage_helper(&src)
}

/// Runs `verb` (`install` / `reset` / `status`) as root.
pub async fn run_helper(
    verb: &'static str,
    stdin_data: Option<String>,
) -> Result<HelperReport, HelperError> {
    let helper = helper_path()?;
    let staged = helper
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with("tuxrgb-helper-"));
    let mut cmd = if package_kind() == PackageKind::Flatpak {
        let mut c = Command::new("flatpak-spawn");
        c.arg("--host").arg("pkexec").arg(&helper).arg(verb);
        c
    } else {
        let mut c = Command::new("pkexec");
        c.arg(&helper).arg(verb);
        c
    };
    cmd.stdin(if stdin_data.is_some() {
        Stdio::piped()
    } else {
        Stdio::null()
    })
    .stdout(Stdio::piped())
    .stderr(Stdio::piped())
    .kill_on_drop(true);
    let mut child = cmd.spawn().map_err(|e| {
        if e.kind() == std::io::ErrorKind::NotFound {
            HelperError::NoPolkit
        } else {
            HelperError::Failed(e.to_string())
        }
    })?;
    if let (Some(data), Some(mut stdin)) = (stdin_data, child.stdin.take()) {
        // The helper may stop before reading everything (refused
        // authentication, early error): its own report below says why, a
        // broken pipe here must not hide it.
        if let Err(e) = stdin.write_all(data.as_bytes()).await {
            tracing::info!("helper stopped reading its input: {e}");
        }
        drop(stdin);
    }
    let out = child.wait_with_output().await;
    if staged {
        let _ = std::fs::remove_file(&helper);
    }
    let out = out.map_err(|e| HelperError::Failed(e.to_string()))?;
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let result = outcome(out.status.code(), &stdout, &stderr);
    if !matches!(result, Ok(_) | Err(HelperError::Cancelled)) {
        // Everything it said, for the diagnosis.
        for line in stdout.lines().chain(stderr.lines()) {
            tracing::warn!("{verb}: {line}");
        }
    }
    result
}

/// What the helper's exit code and output mean.
fn outcome(code: Option<i32>, stdout: &str, stderr: &str) -> Result<HelperReport, HelperError> {
    let error = stdout.lines().find_map(|l| l.strip_prefix("RESULT error "));
    match code {
        Some(0) if stdout.lines().any(|l| l == "RESULT ok") => Ok(HelperReport {
            steps: stdout
                .lines()
                .filter_map(|l| l.strip_prefix("STEP ").map(str::to_owned))
                .collect(),
        }),
        // pkexec: 126 = not authorized / dialog dismissed, 127 = auth failed,
        // or nobody to ask for the password.
        Some(127) if stderr.contains("authentication agent") => Err(HelperError::NoAgent),
        Some(126) | Some(127) => Err(HelperError::Cancelled),
        // Bootloader the helper does not edit (NixOS…): instructions.
        Some(6) => Err(HelperError::Manual(in_this_language(
            error.unwrap_or("modification manuelle nécessaire"),
        ))),
        code => Err(HelperError::Failed(match (error, stderr.trim()) {
            (Some(e), _) => in_this_language(e),
            (None, "") => crate::i18n::trf!("échec (code {})", code.unwrap_or(-1)),
            (None, e) => e.to_owned(),
        })),
    }
}

/// The helper's messages are keys of the catalogue: in the language of the
/// interface, whole or piece by piece (`sdbootutil : …`).
fn in_this_language(msg: &str) -> String {
    let whole = crate::i18n::t(msg);
    if whole != msg || tuxrgb_core::i18n::language() == tuxrgb_core::i18n::Lang::Fr {
        return whole.to_owned();
    }
    msg.split(" : ")
        .map(crate::i18n::t)
        .collect::<Vec<_>>()
        .join(": ")
}

/// Commands the user can paste in a terminal when Polkit is unavailable.
pub fn manual_commands() -> String {
    "sudo cp ~/.config/tuxrgb/60-openrgb.rules /etc/udev/rules.d/60-openrgb.rules\n\
     echo -e 'i2c-dev' | sudo tee /etc/modules-load.d/tuxrgb-i2c.conf\n\
     sudo modprobe i2c-dev\n\
     sudo udevadm control --reload-rules && sudo udevadm trigger"
        .to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_helper_answers() {
        let ok = outcome(
            Some(0),
            "STEP a b\n  RESULT error x\nSTEP c\nRESULT ok\n",
            "",
        );
        assert_eq!(ok.unwrap().steps, ["a b", "c"]);
        // Stopped halfway: not a success.
        assert!(outcome(Some(0), "STEP a\n", "").is_err());
        assert_eq!(
            outcome(Some(5), "STEP a\nRESULT error no space (code 1)\n", "x"),
            Err(HelperError::Failed("no space (code 1)".into()))
        );
        assert_eq!(
            outcome(Some(6), "RESULT error do this\n", ""),
            Err(HelperError::Manual("do this".into()))
        );
        assert_eq!(
            outcome(None, "", "killed"),
            Err(HelperError::Failed("killed".into()))
        );
        // pkexec's own answers.
        let dismissed = "Error executing command as another user: Request dismissed";
        assert_eq!(
            outcome(Some(126), "", dismissed),
            Err(HelperError::Cancelled)
        );
        let refused = "Error executing command as another user: Not authorized\n\n\
                       This incident has been reported.";
        assert_eq!(outcome(Some(127), "", refused), Err(HelperError::Cancelled));
        for nobody in [
            "Error creating textual authentication agent: Error opening current controlling \
             terminal for the process (`/dev/tty'): No such device or address",
            "Error executing command as another user: No authentication agent found.",
        ] {
            assert_eq!(outcome(Some(127), "", nobody), Err(HelperError::NoAgent));
        }
    }

    /// Exercises the AppImage path end to end: helper found under $APPDIR,
    /// staged into $XDG_RUNTIME_DIR, started through "pkexec" (a stub that
    /// simply execs its arguments), stdout parsed.
    #[tokio::test]
    #[ignore = "needs target/debug/tuxrgb-helper (cargo build -p tuxrgb-helper)"]
    async fn runs_staged_helper_through_pkexec() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let built = root.join("target/debug/tuxrgb-helper");
        assert!(built.exists(), "build the helper first");
        let tmp = std::env::temp_dir().join(format!("tuxrgb-runner-{}", std::process::id()));
        let appdir = tmp.join("AppDir");
        std::fs::create_dir_all(appdir.join("usr/libexec/tuxrgb")).unwrap();
        std::fs::copy(&built, appdir.join("usr/libexec/tuxrgb/tuxrgb-helper")).unwrap();
        let bin = tmp.join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        std::fs::write(bin.join("pkexec"), "#!/bin/sh\nexec \"$@\"\n").unwrap();
        std::fs::set_permissions(bin.join("pkexec"), std::fs::Permissions::from_mode(0o755))
            .unwrap();
        let runtime = tmp.join("run");
        std::fs::create_dir_all(&runtime).unwrap();
        // SAFETY: single test touching these variables.
        unsafe {
            std::env::set_var("APPDIR", &appdir);
            std::env::set_var("XDG_RUNTIME_DIR", &runtime);
            let path = std::env::var("PATH").unwrap_or_default();
            std::env::set_var("PATH", format!("{}:{path}", bin.display()));
        }
        let report = run_helper("status", None).await.expect("helper ran");
        // Staged under a unique name, then removed once pkexec returned.
        let leftovers = std::fs::read_dir(runtime.join("tuxrgb")).unwrap().count();
        assert_eq!(leftovers, 0, "staged helper must be deleted after use");
        let _ = report;
        // Invalid rules must be rejected with the helper's own message.
        let err = run_helper(
            "install",
            Some("SUBSYSTEM==\"usb\", RUN+=\"/bin/sh\"\n".into()),
        )
        .await;
        match err {
            Err(HelperError::Failed(m)) => {
                assert!(m.contains("interdite") || m.contains("root"), "{m}")
            }
            other => panic!("unexpected {other:?}"),
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
