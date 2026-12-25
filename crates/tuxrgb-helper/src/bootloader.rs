//! Kernel command line, on every common distribution.
//!
//! The SMBus fix needs one kernel parameter (`acpi_enforce_resources=lax`).
//! How to add it depends on the system, so the method is picked at run time:
//!
//! | System                                   | Method                                    |
//! |------------------------------------------|-------------------------------------------|
//! | Fedora Atomic, Bazzite, Aurora, Bluefin  | `rpm-ostree kargs --append-if-missing`    |
//! | openSUSE (GRUB2-BLS or systemd-boot)     | `/etc/kernel/cmdline` + `sdbootutil`      |
//! | CachyOS, Omarchy… (Limine)               | `/etc/default/limine` + `limine-update`   |
//! | Fedora, RHEL, Nobara (grubby)            | `grubby --update-kernel=ALL --args`       |
//! | Pop!_OS (kernelstub)                     | `kernelstub --add-options`                |
//! | Debian, Ubuntu, Mint, Arch, Gentoo…      | `/etc/default/grub` + grub-mkconfig       |
//! | systemd-boot (Arch, EndeavourOS…)        | `/boot/loader/entries/*.conf` options     |
//! | rEFInd                                   | `/boot/refind_linux.conf`                 |
//! | NixOS, transactional openSUSE, UKI…      | not changed: instructions are returned    |
//!
//! The text edits are pure functions (unit tested below); the helper only
//! writes files it found at fixed, validated locations, keeps a backup of
//! each and records them in the manifest so « Réinitialiser » can take the
//! parameter out again.

use std::fmt::Write as _;
use std::path::Path;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Method {
    RpmOstree,
    Grubby,
    Kernelstub,
    /// `/etc/default/grub`, then this regeneration command.
    Grub {
        regen: Vec<&'static str>,
    },
    /// Loader entries (and `/etc/kernel/cmdline` when present).
    SystemdBoot {
        entries: Vec<String>,
    },
    /// openSUSE: `/etc/kernel/cmdline`, applied by `sdbootutil`, which also
    /// keeps the measurements of an encrypted disk up to date.
    Sdbootutil,
    /// `/etc/default/limine`, then this regeneration command.
    Limine {
        regen: &'static str,
    },
    Refind,
    /// Nothing is changed automatically; the message explains what to do
    /// (translated by the interface: these texts are keys of its catalogue).
    Manual(&'static str),
}

impl Method {
    pub fn name(&self) -> &'static str {
        match self {
            Method::RpmOstree => "rpm-ostree",
            Method::Grubby => "grubby",
            Method::Kernelstub => "kernelstub",
            Method::Grub { .. } => "grub",
            Method::SystemdBoot { .. } => "systemd-boot",
            Method::Sdbootutil => "sdbootutil",
            Method::Limine { .. } => "limine",
            Method::Refind => "refind",
            Method::Manual(_) => "manual",
        }
    }
}

pub const GRUB_DEFAULT: &str = "/etc/default/grub";
pub const KERNEL_CMDLINE: &str = "/etc/kernel/cmdline";
pub const REFIND_CONF: &str = "/boot/refind_linux.conf";
/// limine-entry-tool (CachyOS, Omarchy…).
pub const LIMINE_DEFAULT: &str = "/etc/default/limine";
/// CachyOS and Manjaro rebuild the systemd-boot entries from it at every
/// kernel update.
pub const SDBOOT_MANAGE: &str = "/etc/sdboot-manage.conf";
const ENTRY_DIRS: &[&str] = &[
    "/boot/loader/entries",
    "/efi/loader/entries",
    "/boot/efi/loader/entries",
];
/// Limine configuration without its entry tool.
const LIMINE_CONF: &[&str] = &[
    "/boot/limine.conf",
    "/boot/limine/limine.conf",
    "/boot/EFI/limine/limine.conf",
    "/boot/EFI/arch-limine/limine.conf",
    "/boot/EFI/BOOT/limine.conf",
    "/efi/limine.conf",
    "/efi/EFI/limine/limine.conf",
    "/boot/efi/limine.conf",
    "/boot/efi/EFI/limine/limine.conf",
    "/boot/efi/EFI/BOOT/limine.conf",
];

const NIXOS: &str = "NixOS : ajoutez boot.kernelParams = [ \"acpi_enforce_resources=lax\" ]; \
     à configuration.nix puis lancez nixos-rebuild switch.";
/// Access to the devices, where the system's files are generated.
pub const NIXOS_ACCESS: &str = "NixOS : ajoutez services.udev.packages = [ pkgs.openrgb ]; et \
     hardware.i2c.enable = true; à configuration.nix, lancez nixos-rebuild switch puis \
     redémarrez.";
const TRANSACTIONAL: &str = "Système transactionnel : lancez « sudo transactional-update shell », \
     ajoutez acpi_enforce_resources=lax à GRUB_CMDLINE_LINUX_DEFAULT dans /etc/default/grub \
     puis « grub2-mkconfig -o /boot/grub2/grub.cfg », quittez et redémarrez.";
const OSTREE: &str = "Système OSTree : lancez « sudo ostree admin kargs edit-in-place \
     --append-if-missing=acpi_enforce_resources=lax » puis redémarrez.";
const ABROOT: &str = "Vanilla OS : lancez « sudo abroot kargs edit », ajoutez \
     acpi_enforce_resources=lax à la fin de la ligne, enregistrez puis redémarrez.";
const SDBOOTUTIL: &str = "openSUSE : ajoutez acpi_enforce_resources=lax à la fin de \
     /etc/kernel/cmdline, lancez « sudo sdbootutil update-all-entries » puis redémarrez.";
const UKI: &str = "Image de démarrage unifiée (UKI) : ajoutez acpi_enforce_resources=lax à la \
     fin de /etc/kernel/cmdline, reconstruisez l'image (« sudo mkinitcpio -P » sur Arch) puis \
     redémarrez.";
pub const LIMINE: &str = "Limine : ajoutez acpi_enforce_resources=lax à la fin de chaque ligne \
     « cmdline: » du fichier limine.conf (dans /boot ou /efi), puis redémarrez.";
/// `limine-entry-tool` does not read its settings the way they are written.
pub const LIMINE_SETTINGS: &str = "Limine : ajoutez acpi_enforce_resources=lax à la fin de la \
     ligne KERNEL_CMDLINE[default] de /etc/default/limine, lancez « sudo limine-update » puis \
     redémarrez.";
/// The boot entries can be incomplete: said until it is repaired.
pub const LIMINE_FAILED: &str = "limine-update a échoué : lancez « sudo limine-update » dans un \
     terminal et corrigez l'erreur affichée avant de redémarrer.";
pub const BUSY: &str =
    "Le système est en train de se mettre à jour : réessayez quand c'est terminé.";
/// The generated configuration does not carry the parameter in the end.
pub const NOT_APPLIED: &str = "Le paramètre n'apparaît pas dans la configuration de démarrage : \
     ajoutez acpi_enforce_resources=lax à GRUB_CMDLINE_LINUX_DEFAULT dans /etc/default/grub, \
     relancez « sudo update-grub » (ou grub-mkconfig) puis redémarrez.";
const UNKNOWN: &str = "Chargeur de démarrage non reconnu : ajoutez acpi_enforce_resources=lax aux \
     paramètres du noyau (ligne « options » ou « linux ») puis redémarrez.";

/// Paths the helper may ever edit for the kernel command line.
pub fn editable_path(path: &str) -> bool {
    if [
        GRUB_DEFAULT,
        KERNEL_CMDLINE,
        REFIND_CONF,
        LIMINE_DEFAULT,
        SDBOOT_MANAGE,
    ]
    .contains(&path)
    {
        return true;
    }
    ENTRY_DIRS.iter().any(|dir| {
        path.strip_prefix(dir)
            .and_then(|rest| rest.strip_prefix('/'))
            .is_some_and(|name| {
                name.ends_with(".conf")
                    && name.len() < 128
                    && !name.starts_with('.')
                    && name
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '+'))
            })
    })
}

/// Edit that adds the parameter to `path`, and the one that takes it out.
type Edit = fn(&str, &str) -> Option<String>;

pub fn edits(path: &str) -> (Edit, Edit) {
    match path {
        GRUB_DEFAULT => (grub_add, grub_remove),
        KERNEL_CMDLINE => (cmdline_add, cmdline_remove),
        REFIND_CONF => (refind_add, refind_remove),
        LIMINE_DEFAULT => (limine_add, limine_remove),
        SDBOOT_MANAGE => (sdboot_manage_add, sdboot_manage_remove),
        _ => (entry_add, entry_remove),
    }
}

/// Chooses how to change the kernel command line on this system.
pub fn detect(has_tool: impl Fn(&str) -> bool) -> Method {
    let read = |p: &str| std::fs::read_to_string(p).unwrap_or_default();
    let os = read("/etc/os-release");
    let os_id = os_field(&os, "ID");
    if Path::new("/run/ostree-booted").exists() {
        return if has_tool("rpm-ostree") {
            Method::RpmOstree
        } else {
            Method::Manual(OSTREE)
        };
    }
    if os_id == "nixos" || Path::new("/etc/NIXOS").exists() {
        return Method::Manual(NIXOS);
    }
    if has_tool("abroot") {
        return Method::Manual(ABROOT);
    }
    // openSUSE writes which loader it manages there.
    let suse_loader = read("/etc/sysconfig/bootloader");
    if has_tool("sdbootutil")
        && ["grub2-bls", "systemd-boot"].contains(&os_field(&suse_loader, "LOADER_TYPE"))
    {
        return if Path::new(KERNEL_CMDLINE).is_file() {
            Method::Sdbootutil
        } else {
            Method::Manual(SDBOOTUTIL)
        };
    }
    if has_tool("transactional-update") && read_only_root() {
        return Method::Manual(TRANSACTIONAL);
    }
    // Several loaders can be installed: the one this session started with
    // says so to the system (Boot Loader Interface).
    let active = active_loader().unwrap_or_default();
    let limine_conf = || LIMINE_CONF.iter().any(|p| Path::new(p).is_file());
    let limine = active.starts_with("limine")
        || (active.is_empty()
            && has_tool("limine-entry-tool")
            && (Path::new(LIMINE_DEFAULT).is_file() || limine_conf()));
    if limine {
        return match limine_regen(&has_tool) {
            Some(regen) if limine_source().is_some() => Method::Limine { regen },
            _ => Method::Manual(LIMINE),
        };
    }
    // Fedora's (a Debian system can have a grubby that edits grub.cfg, lost
    // at the next update).
    if has_tool("grubby") && !has_tool("update-grub") {
        return Method::Grubby;
    }
    if has_tool("kernelstub") {
        return Method::Kernelstub;
    }
    let entries = loader_entries();
    if active.starts_with("systemd-boot") {
        if !entries.is_empty() {
            return Method::SystemdBoot { entries };
        }
        if unified_images() {
            return Method::Manual(UKI);
        }
    }
    if Path::new(GRUB_DEFAULT).is_file()
        && let Some(regen) = grub_regen(&has_tool)
    {
        return Method::Grub { regen };
    }
    if !entries.is_empty() {
        return Method::SystemdBoot { entries };
    }
    if Path::new(REFIND_CONF).is_file() {
        return Method::Refind;
    }
    if limine_conf() {
        return Method::Manual(LIMINE);
    }
    if unified_images() {
        return Method::Manual(UKI);
    }
    Method::Manual(UNKNOWN)
}

fn grub_regen(has_tool: &impl Fn(&str) -> bool) -> Option<Vec<&'static str>> {
    if has_tool("update-grub") {
        Some(vec!["update-grub"])
    } else if has_tool("grub-mkconfig") && Path::new("/boot/grub/grub.cfg").exists() {
        Some(vec!["grub-mkconfig", "-o", "/boot/grub/grub.cfg"])
    } else if has_tool("grub2-mkconfig") && Path::new("/boot/grub2/grub.cfg").exists() {
        Some(vec!["grub2-mkconfig", "-o", "/boot/grub2/grub.cfg"])
    } else {
        None
    }
}

/// The command that applies the settings files of a method (`None`: they
/// are read directly at boot).
pub fn apply_command(method: &str, has_tool: impl Fn(&str) -> bool) -> Option<Vec<&'static str>> {
    match method {
        "grub" => grub_regen(&has_tool),
        "limine" => limine_regen(&has_tool).map(|t| vec![t]),
        "sdbootutil" => Some(vec!["sdbootutil", "update-all-entries"]),
        _ => None,
    }
}

fn limine_regen(has_tool: &impl Fn(&str) -> bool) -> Option<&'static str> {
    ["limine-update", "limine-mkinitcpio", "limine-dracut"]
        .into_iter()
        .find(|t| has_tool(t))
}

/// What GRUB will really read, after its regeneration: `Some(false)` when
/// its menu exists and does not carry the parameter.
pub fn grub_applied(karg: &str) -> Option<bool> {
    let menus: Vec<String> = ["/boot/grub/grub.cfg", "/boot/grub2/grub.cfg"]
        .iter()
        .filter_map(|p| std::fs::read(p).ok())
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .collect();
    if menus.is_empty() {
        return None;
    }
    Some(
        menus.iter().any(|m| m.lines().any(|l| has_token(l, karg)))
            // GRUB with loader entries.
            || loader_entries().iter().any(|p| {
                std::fs::read_to_string(p)
                    .is_ok_and(|t| t.lines().any(|l| has_token(l, karg)))
            }),
    )
}

/// The boot loader this session started with, in lower case.
fn active_loader() -> Option<String> {
    let raw =
        std::fs::read("/sys/firmware/efi/efivars/LoaderInfo-4a67b082-0a4c-41cf-b6c7-440b29bb8c4f")
            .ok()?;
    efi_string(&raw)
}

/// An EFI variable: 4 bytes of attributes, then UTF-16.
fn efi_string(raw: &[u8]) -> Option<String> {
    let units: Vec<u16> = raw
        .get(4..)?
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    Some(String::from_utf16_lossy(&units).to_lowercase())
}

/// Kernels packed with their command line (`EFI/Linux/*.efi`).
fn unified_images() -> bool {
    ["/boot/EFI/Linux", "/efi/EFI/Linux", "/boot/efi/EFI/Linux"]
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(std::iter::Iterator::flatten)
        .any(|e| {
            e.path()
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("efi"))
        })
}

/// Where limine-entry-tool takes the kernel parameters from.
#[derive(Debug, PartialEq, Eq)]
pub enum LimineSource {
    /// Its settings files. The keys set outside `/etc/default/limine` get
    /// a line of their own there (that file is read last).
    Settings { elsewhere: Vec<String> },
    /// They say nothing: `/etc/kernel/cmdline`.
    KernelCmdline,
}

/// `None`: the tool copies the running command line, there is no file to
/// edit (a lone added line would replace that whole command line).
pub fn limine_source() -> Option<LimineSource> {
    let read = |p: &Path| std::fs::read_to_string(p).unwrap_or_default();
    let mut others = vec![read(Path::new("/etc/limine-entry-tool.conf"))];
    for dir in ["/usr/share/limine-entry-tool.d", "/etc/limine-entry-tool.d"] {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if e.path().extension().is_some_and(|x| x == "conf") {
                others.push(read(&e.path()));
            }
        }
    }
    limine_plan(
        &read(Path::new(LIMINE_DEFAULT)),
        &others,
        Path::new(KERNEL_CMDLINE).is_file(),
    )
}

fn limine_plan(settings: &str, others: &[String], kernel_cmdline: bool) -> Option<LimineSource> {
    let here = limine_keys(settings);
    let mut elsewhere: Vec<String> = others.iter().flat_map(|t| limine_keys(t)).collect();
    elsewhere.retain(|k| !here.contains(k) && k != "fallback");
    elsewhere.sort();
    elsewhere.dedup();
    if !here.is_empty() || !elsewhere.is_empty() {
        Some(LimineSource::Settings { elsewhere })
    } else {
        kernel_cmdline.then_some(LimineSource::KernelCmdline)
    }
}

fn os_field<'a>(os_release: &'a str, key: &str) -> &'a str {
    os_release
        .lines()
        .filter_map(|l| l.trim().strip_prefix(key)?.strip_prefix('='))
        .next_back()
        .map_or("", |v| v.trim().trim_matches(['"', '\'']))
}

fn read_only_root() -> bool {
    std::fs::read_to_string("/proc/mounts")
        .unwrap_or_default()
        .lines()
        .any(|l| {
            let f: Vec<&str> = l.split_whitespace().collect();
            f.len() > 3 && f[1] == "/" && f[3].split(',').any(|o| o == "ro")
        })
}

/// systemd-boot entries that carry an `options` line.
pub fn loader_entries() -> Vec<String> {
    let mut out = Vec::new();
    for dir in ENTRY_DIRS {
        let Ok(it) = std::fs::read_dir(dir) else {
            continue;
        };
        for e in it.flatten() {
            let path = e.path();
            let Some(p) = path.to_str() else { continue };
            if !editable_path(p) || !e.file_type().is_ok_and(|t| t.is_file()) {
                continue;
            }
            if std::fs::read_to_string(&path).is_ok_and(|t| t.lines().any(is_options)) {
                out.push(p.to_owned());
            }
        }
    }
    out.sort();
    out
}

fn is_options(line: &str) -> bool {
    line.trim_start()
        .strip_prefix("options")
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([' ', '\t']))
}

fn has_token(line: &str, karg: &str) -> bool {
    line.split(|c: char| c.is_whitespace() || c == '"' || c == '\'')
        .any(|t| t == karg)
}

/// The parameter is set in `text`, outside comments.
pub fn mentions(text: &str, karg: &str) -> bool {
    text.lines()
        .any(|l| !l.trim_start().starts_with('#') && has_token(l, karg))
}

// ---------------------------------------------------------------- shell files

/// The shell word `s` starts with: its length and, when it ends with a
/// quoted part, the places of its two quotes. Quotes can hold spaces and
/// line breaks. `None`: a quote is never closed.
fn shell_word(s: &str) -> Option<(usize, Option<(usize, usize)>)> {
    let mut open: Option<(usize, char)> = None;
    let mut last = None;
    let mut chars = s.char_indices();
    while let Some((i, c)) = chars.next() {
        match (open, c) {
            (Some((start, q)), _) if c == q => {
                open = None;
                last = Some((start, i));
            }
            (Some((_, '"')), '\\') => {
                chars.next();
            }
            (Some(_), _) => {}
            (None, '"' | '\'') => {
                open = Some((i, c));
                last = None;
            }
            (None, '\\') => {
                chars.next();
                last = None;
            }
            (None, _) if c.is_whitespace() || c == ';' => return Some((i, last)),
            (None, _) => last = None,
        }
    }
    open.is_none().then_some((s.len(), last))
}

/// Offset of the value of every `KEY=` / `KEY+=` line of a shell file.
fn assignments(text: &str, key: &str) -> Vec<usize> {
    let mut out = Vec::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let indent = line.len() - line.trim_start().len();
        if let Some(rest) = line[indent..].strip_prefix(key)
            && let Some(value) = rest.strip_prefix("+=").or_else(|| rest.strip_prefix('='))
        {
            out.push(at + line.len() - value.len());
        }
        at += line.len();
    }
    out
}

/// Adds `karg` to the last assignment of the first of `keys` that is set
/// (the last one is the one that counts), whatever its writing: quotes,
/// several lines, a comment after it. No assignment at all: a new line.
fn shell_add(text: &str, keys: &[&str], karg: &str) -> Option<String> {
    if mentions(text, karg) {
        return None;
    }
    let Some(at) = keys
        .iter()
        .find_map(|k| assignments(text, k).last().copied())
    else {
        let mut out = text.to_owned();
        if !out.is_empty() && !out.ends_with('\n') {
            out.push('\n');
        }
        let _ = writeln!(out, "{}=\"{karg}\"", keys.first()?);
        return Some(out);
    };
    let value = &text[at..];
    let (len, quotes) = shell_word(value)?;
    let word = &value[..len];
    let new = match quotes {
        Some((open, close)) => {
            let inside = &word[open + 1..close];
            let space = if inside.is_empty() || inside.ends_with(char::is_whitespace) {
                ""
            } else {
                " "
            };
            format!("{}{space}{karg}{}", &word[..close], &word[close..])
        }
        None if word.is_empty() => format!("\"{karg}\""),
        None if word.contains(['\\', '"', '\'']) => format!("{word}\" {karg}\""),
        None => format!("\"{word} {karg}\""),
    };
    Some(format!("{}{new}{}", &text[..at], &value[len..]))
}

const GRUB_KEYS: &[&str] = &["GRUB_CMDLINE_LINUX_DEFAULT", "GRUB_CMDLINE_LINUX"];

/// Adds `karg` to `GRUB_CMDLINE_LINUX_DEFAULT` (or `GRUB_CMDLINE_LINUX`).
/// `None` when it is already there, or when the file cannot be understood.
pub fn grub_add(text: &str, karg: &str) -> Option<String> {
    shell_add(text, GRUB_KEYS, karg)
}

/// Removes every occurrence of `karg` from the GRUB settings.
pub fn grub_remove(text: &str, karg: &str) -> Option<String> {
    edit_lines(text, karg, |t| !t.starts_with('#'))
}

/// `sdboot-manage` (CachyOS, Manjaro): options of the entries it writes.
pub fn sdboot_manage_add(text: &str, karg: &str) -> Option<String> {
    shell_add(text, &["LINUX_OPTIONS"], karg)
}

pub fn sdboot_manage_remove(text: &str, karg: &str) -> Option<String> {
    edit_lines(text, karg, |t| !t.starts_with('#'))
}

// ---------------------------------------------------------------- entries

/// Adds `karg` to the (last) `options` line of a loader entry.
pub fn entry_add(text: &str, karg: &str) -> Option<String> {
    if text.lines().any(|l| is_options(l) && has_token(l, karg)) {
        return None;
    }
    append_to_last(text, karg, is_options)
}

pub fn entry_remove(text: &str, karg: &str) -> Option<String> {
    edit_lines(text, karg, is_options)
}

/// `/etc/kernel/cmdline`: parameters, on one line or several.
pub fn cmdline_add(text: &str, karg: &str) -> Option<String> {
    if mentions(text, karg) {
        return None;
    }
    let parameters = |l: &str| !l.trim().is_empty() && !l.trim_start().starts_with('#');
    let mut out = match append_to_last(text, karg, parameters) {
        Some(out) => out,
        None if text.is_empty() || text.ends_with('\n') => format!("{text}{karg}"),
        None => format!("{text}\n{karg}"),
    };
    if !out.ends_with('\n') {
        out.push('\n');
    }
    Some(out)
}

pub fn cmdline_remove(text: &str, karg: &str) -> Option<String> {
    edit_lines(text, karg, |t| !t.starts_with('#'))
}

/// Adds ` karg` at the end of the last line that `matches`.
fn append_to_last(text: &str, karg: &str, matches: impl Fn(&str) -> bool) -> Option<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let last = lines.iter().rposition(|l| matches(l))?;
    let mut out = String::with_capacity(text.len() + karg.len() + 1);
    for (i, line) in lines.iter().enumerate() {
        if i == last {
            let body = line.trim_end();
            out.push_str(body);
            out.push(' ');
            out.push_str(karg);
            // Its own line ending (CRLF on a partition Windows edited).
            let ending = line.trim_end_matches(['\n', '\r']).len();
            out.push_str(&line[ending..]);
        } else {
            out.push_str(line);
        }
    }
    Some(out)
}

/// rEFInd: `"Title" "options"` lines; the option string is the 2nd quote.
pub fn refind_add(text: &str, karg: &str) -> Option<String> {
    let mut changed = false;
    let mut out = String::with_capacity(text.len() + 2 * karg.len());
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        let quotes: Vec<usize> = body.match_indices('"').map(|(i, _)| i).collect();
        if body.trim_start().starts_with('#') || quotes.len() < 4 || has_token(body, karg) {
            out.push_str(line);
            continue;
        }
        let close = quotes[3];
        let inner = body[quotes[2] + 1..close].trim_end();
        out.push_str(&body[..=quotes[2]]);
        out.push_str(inner);
        if !inner.is_empty() {
            out.push(' ');
        }
        out.push_str(karg);
        out.push_str(&body[close..]);
        if line.ends_with('\n') {
            out.push('\n');
        }
        changed = true;
    }
    changed.then_some(out)
}

pub fn refind_remove(text: &str, karg: &str) -> Option<String> {
    edit_lines(text, karg, |t| !t.starts_with('#'))
}

// ---------------------------------------------------------------- Limine

/// `KERNEL_CMDLINE[key]=value` / `KERNEL_CMDLINE["key"]+=value`: the key
/// (`default` when there is none) and where the value starts.
fn limine_line(line: &str) -> Option<(&str, usize)> {
    let rest = line.trim_start().strip_prefix("KERNEL_CMDLINE")?;
    let (key, rest) = match rest.strip_prefix('[') {
        Some(inner) => {
            let (key, rest) = inner.split_once(']')?;
            (key.trim().trim_matches(['"', '\'']), rest)
        }
        None => ("default", rest),
    };
    let value = rest
        .trim_start()
        .strip_prefix("+=")
        .or_else(|| rest.trim_start().strip_prefix('='))?;
    Some((key, line.len() - value.len()))
}

/// Kernel names with a command line of their own (and `default`).
fn limine_keys(text: &str) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for (key, _) in text.lines().filter_map(limine_line) {
        if !keys.iter().any(|k| k == key) {
            keys.push(key.to_owned());
        }
    }
    keys
}

/// Adds `karg` to every kernel command line set in `/etc/default/limine`
/// (the last line of each: a kernel's own line replaces the default one).
/// The rescue entries (`fallback`) are left alone.
pub fn limine_add(text: &str, karg: &str) -> Option<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    let mut last: Vec<(String, usize)> = Vec::new();
    let mut done: Vec<String> = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let Some((key, _)) = limine_line(line) else {
            continue;
        };
        if key == "fallback" {
            continue;
        }
        if has_token(line, karg) {
            done.push(key.to_owned());
        }
        match last.iter_mut().find(|(k, _)| k == key) {
            Some(entry) => entry.1 = i,
            None => last.push((key.to_owned(), i)),
        }
    }
    last.retain(|(k, _)| !done.contains(k));
    if last.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(text.len() + 2 * karg.len());
    for (i, line) in lines.iter().enumerate() {
        if !last.iter().any(|(_, at)| *at == i) {
            out.push_str(line);
            continue;
        }
        let body = line.trim_end();
        let (_, at) = limine_line(body)?;
        let value = body[at..].trim_start();
        // The tool takes the rest of the line as it is, less one quote at
        // each end: the quotes inside are the parameters' own.
        let quoted = value.len() >= 2 && value.starts_with('"') && value.ends_with('"');
        let kept = if quoted {
            &body[..body.len() - 1]
        } else {
            body
        };
        out.push_str(kept);
        if !(quoted && value.len() == 2) && !kept.ends_with([' ', '=']) {
            out.push(' ');
        }
        out.push_str(karg);
        if quoted {
            out.push('"');
        }
        out.push_str(&line[body.len()..]);
    }
    Some(out)
}

/// Lines for the command lines that other settings files define: `+=`
/// completes them.
pub fn limine_complete(text: &str, elsewhere: &[String], karg: &str) -> String {
    let mut out = text.to_owned();
    if !out.is_empty() && !out.ends_with('\n') {
        out.push('\n');
    }
    for key in elsewhere {
        let key = if key == "default" {
            key.clone()
        } else {
            format!("\"{key}\"")
        };
        let _ = writeln!(out, "KERNEL_CMDLINE[{key}]+=\"{karg}\"");
    }
    out
}

pub fn limine_remove(text: &str, karg: &str) -> Option<String> {
    let out = edit_lines(text, karg, |t| t.starts_with("KERNEL_CMDLINE"))?;
    // A line that carried nothing else goes with it.
    Some(
        out.split_inclusive('\n')
            .filter(|l| {
                !limine_line(l).is_some_and(|(_, at)| l[at..].trim().trim_matches('"').is_empty())
            })
            .collect(),
    )
}

/// Every parameter of the command line `before` is still in `after`, with
/// `karg`: the tool really read the file the way it was meant.
pub fn command_line_kept(before: &str, after: &str, karg: &str) -> bool {
    has_token(after, karg) && before.split_whitespace().all(|p| has_piece(after, p))
}

fn has_piece(line: &str, piece: &str) -> bool {
    line.split_whitespace().any(|p| p == piece)
}

// ---------------------------------------------------------------- removal

/// Removes the token `karg` (and one separating space) from matching lines.
fn edit_lines(text: &str, karg: &str, matches: impl Fn(&str) -> bool) -> Option<String> {
    let mut changed = false;
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let body = line.trim_end_matches('\n');
        if matches(body.trim_start()) && has_token(body, karg) {
            let mut s = body.to_owned();
            while let Some((i, len)) = [format!(" {karg}"), format!("{karg} "), karg.to_owned()]
                .iter()
                .find_map(|pattern| Some((find_token(&s, pattern, karg)?, pattern.len())))
            {
                s.replace_range(i..i + len, "");
            }
            out.push_str(&s);
            if line.ends_with('\n') {
                out.push('\n');
            }
            changed = true;
        } else {
            out.push_str(line);
        }
    }
    changed.then_some(out)
}

/// Position of `pattern` (which contains `karg`) where `karg` is a whole
/// token, not part of a longer parameter.
fn find_token(s: &str, pattern: &str, karg: &str) -> Option<usize> {
    let offset = pattern.find(karg)?;
    s.match_indices(pattern).map(|(i, _)| i).find(|&i| {
        let start = i + offset;
        let end = start + karg.len();
        let before = s[..start].chars().next_back();
        let after = s[end..].chars().next();
        let sep = |c: Option<char>| c.is_none_or(|c| c.is_whitespace() || c == '"' || c == '\'');
        sep(before) && sep(after)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const K: &str = "acpi_enforce_resources=lax";

    #[test]
    fn grub_line_gets_the_parameter_once() {
        let text = "GRUB_TIMEOUT=5\nGRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash\"\nGRUB_CMDLINE_LINUX=\"\"\n";
        let out = grub_add(text, K).unwrap();
        assert!(out.contains(&format!("GRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash {K}\"")));
        assert!(out.contains("GRUB_CMDLINE_LINUX=\"\"\n"));
        assert!(out.starts_with("GRUB_TIMEOUT=5\n"));
        assert_eq!(grub_add(&out, K), None, "never added twice");
        let back = grub_remove(&out, K).unwrap();
        assert_eq!(back, text);
    }

    #[test]
    fn grub_variants() {
        // Only GRUB_CMDLINE_LINUX, single quotes, empty value.
        assert_eq!(
            grub_add("GRUB_CMDLINE_LINUX='rhgb'\n", K).unwrap(),
            format!("GRUB_CMDLINE_LINUX='rhgb {K}'\n")
        );
        assert_eq!(
            grub_add("GRUB_CMDLINE_LINUX_DEFAULT=\"\"\n", K).unwrap(),
            format!("GRUB_CMDLINE_LINUX_DEFAULT=\"{K}\"\n")
        );
        assert_eq!(
            grub_add("GRUB_TIMEOUT=5\n", K).unwrap(),
            format!("GRUB_TIMEOUT=5\nGRUB_CMDLINE_LINUX_DEFAULT=\"{K}\"\n")
        );
        // A longer parameter with the same prefix is not "already there".
        let t = "GRUB_CMDLINE_LINUX_DEFAULT=\"acpi_enforce_resources=lax2\"\n";
        assert!(grub_add(t, K).unwrap().contains(&format!("lax2 {K}")));
    }

    /// The words a shell gives to the GRUB parameters of `text`: the files
    /// are read by a shell, so is the judge.
    fn in_a_shell(text: &str, variable: &str) -> Option<Vec<String>> {
        let out = std::process::Command::new("sh")
            .arg("-c")
            .arg(format!("set -e\n{text}\nprintf '%s' \"${variable}\""))
            .output()
            .expect("sh");
        (out.status.success() && out.stderr.is_empty()).then(|| {
            String::from_utf8_lossy(&out.stdout)
                .split_whitespace()
                .map(str::to_owned)
                .collect()
        })
    }

    #[test]
    fn grub_settings_stay_valid_however_they_are_written() {
        let cases = [
            "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash\"\n",
            "GRUB_CMDLINE_LINUX_DEFAULT='quiet splash'\n",
            "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash\"",
            // A comment after the value.
            "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash\" # mine, do not touch\nX=1\n",
            "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet splash\"   \n",
            // On several lines.
            "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet \\\n  splash\"\nX=1\n",
            "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet\nsplash\"\nX=1\n",
            // No quotes, pieces glued together.
            "GRUB_CMDLINE_LINUX_DEFAULT=quiet\n",
            "GRUB_CMDLINE_LINUX_DEFAULT=quiet # x\n",
            "GRUB_CMDLINE_LINUX_DEFAULT=quiet\\ splash\n",
            "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet\"' splash'\n",
            "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet \"splash\n",
            "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet foo=\\\"a b\\\"\"\n",
            // Nothing in it.
            "GRUB_CMDLINE_LINUX_DEFAULT=\n",
            "GRUB_CMDLINE_LINUX_DEFAULT=\"\"\n",
            "GRUB_CMDLINE_LINUX_DEFAULT=\" \"\n",
            "GRUB_CMDLINE_LINUX_DEFAULT= # nothing\n",
            // Set twice: the last one counts.
            "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet\"\nGRUB_CMDLINE_LINUX_DEFAULT=\"splash\"\n",
            "GRUB_CMDLINE_LINUX_DEFAULT=\"quiet\"\nGRUB_CMDLINE_LINUX_DEFAULT=\"$GRUB_CMDLINE_LINUX_DEFAULT splash\"\n",
            // Gentoo: everything is commented out.
            "# GRUB\n#GRUB_CMDLINE_LINUX_DEFAULT=\"\"\n#GRUB_CMDLINE_LINUX=\"\"\n",
            "GRUB_TIMEOUT=5",
            "",
        ];
        for text in cases {
            let before = in_a_shell(text, "GRUB_CMDLINE_LINUX_DEFAULT").expect("valid case");
            let out = grub_add(text, K).unwrap_or_else(|| panic!("not added: {text:?}"));
            let after = in_a_shell(&out, "GRUB_CMDLINE_LINUX_DEFAULT")
                .unwrap_or_else(|| panic!("the shell refuses: {out:?}"));
            let mut expected = before.clone();
            expected.push(K.to_owned());
            assert_eq!(after, expected, "{text:?} -> {out:?}");
            assert_eq!(grub_add(&out, K), None, "never added twice: {out:?}");
            // And back.
            let back = grub_remove(&out, K).expect("removed");
            let words = in_a_shell(&back, "GRUB_CMDLINE_LINUX_DEFAULT").expect("valid");
            assert_eq!(words, before, "{out:?} -> {back:?}");
        }
        // A `+=` line (bash only, sdboot-manage).
        assert_eq!(
            grub_add("GRUB_CMDLINE_LINUX_DEFAULT+=\" quiet\"\n", K).unwrap(),
            format!("GRUB_CMDLINE_LINUX_DEFAULT+=\" quiet {K}\"\n")
        );
        // A quote that is never closed: not touched.
        assert_eq!(grub_add("GRUB_CMDLINE_LINUX_DEFAULT=\"quiet\n", K), None);
        // Set in a comment only: that is not set.
        let text = format!("#GRUB_CMDLINE_LINUX=\"{K}\"\nGRUB_CMDLINE_LINUX=\"rhgb\"\n");
        assert_eq!(
            grub_add(&text, K).unwrap(),
            format!("#GRUB_CMDLINE_LINUX=\"{K}\"\nGRUB_CMDLINE_LINUX=\"rhgb {K}\"\n")
        );
    }

    #[test]
    fn sdboot_manage_options() {
        let text = "# Config file for sdboot-manage\nLINUX_OPTIONS=\"nowatchdog quiet splash\"\nUSE_UKI=\"no\"\n";
        let out = sdboot_manage_add(text, K).unwrap();
        assert!(out.contains(&format!("LINUX_OPTIONS=\"nowatchdog quiet splash {K}\"\n")));
        assert_eq!(sdboot_manage_add(&out, K), None);
        assert_eq!(sdboot_manage_remove(&out, K).unwrap(), text);
        // Manjaro ships it commented out.
        let text = "#LINUX_OPTIONS=\"\"\n";
        assert_eq!(
            sdboot_manage_add(text, K).unwrap(),
            format!("#LINUX_OPTIONS=\"\"\nLINUX_OPTIONS=\"{K}\"\n")
        );
    }

    /// Checked against limine-entry-tool 1.41 (`--get-cmdline`).
    #[test]
    fn limine_settings() {
        // CachyOS writes this one.
        let text = "ESP_PATH=\"/boot\"\n\
                    KERNEL_CMDLINE[default]+=\"nowatchdog rw rootflags=subvol=/@ root=UUID=0d\"\n\
                    BOOT_ORDER=\"*, *lts, *fallback, Snapshots\"\n";
        let out = limine_add(text, K).unwrap();
        assert!(out.contains(&format!(
            "KERNEL_CMDLINE[default]+=\"nowatchdog rw rootflags=subvol=/@ root=UUID=0d {K}\"\n"
        )));
        assert_eq!(limine_add(&out, K), None, "never added twice");
        assert_eq!(limine_remove(&out, K).unwrap(), text);

        let one = |line: &str| limine_add(&format!("{line}\n"), K).map(|o| o.trim_end().to_owned());
        // Without quotes, and with quotes that belong to a parameter.
        assert_eq!(
            one("KERNEL_CMDLINE[default]=rw root=UUID=1").unwrap(),
            format!("KERNEL_CMDLINE[default]=rw root=UUID=1 {K}")
        );
        assert_eq!(
            one("KERNEL_CMDLINE[default]+=rw acpi_osi=\"Linux\"").unwrap(),
            format!("KERNEL_CMDLINE[default]+=rw acpi_osi=\"Linux\" {K}")
        );
        assert_eq!(
            one("KERNEL_CMDLINE=\"rw root=UUID=1\"").unwrap(),
            format!("KERNEL_CMDLINE=\"rw root=UUID=1 {K}\"")
        );
        assert_eq!(
            one("KERNEL_CMDLINE[default]=\"\"").unwrap(),
            format!("KERNEL_CMDLINE[default]=\"{K}\"")
        );
        // Comments and other settings are not command lines.
        assert_eq!(one("#KERNEL_CMDLINE[default]+=quiet splash"), None);
        assert_eq!(one("ESP_PATH=\"/boot\""), None);

        // Several lines for one kernel: the last one, once. A kernel with
        // its own line does not get the default one. Not the rescue entry.
        let text = "KERNEL_CMDLINE[default]=\"rw root=UUID=1\"\n\
                    KERNEL_CMDLINE[default]+=\"quiet splash\"\n\
                    KERNEL_CMDLINE[\"linux-lts\"]=\"rw root=UUID=1 debug\"\n\
                    KERNEL_CMDLINE[fallback]=\"rw root=UUID=1\"\n";
        let out = limine_add(text, K).unwrap();
        assert_eq!(
            out,
            format!(
                "KERNEL_CMDLINE[default]=\"rw root=UUID=1\"\n\
                 KERNEL_CMDLINE[default]+=\"quiet splash {K}\"\n\
                 KERNEL_CMDLINE[\"linux-lts\"]=\"rw root=UUID=1 debug {K}\"\n\
                 KERNEL_CMDLINE[fallback]=\"rw root=UUID=1\"\n"
            )
        );
        assert_eq!(limine_remove(&out, K).unwrap(), text);
        // One of the two already has it: only the other one is completed.
        let half =
            format!("KERNEL_CMDLINE[default]=\"rw {K}\"\nKERNEL_CMDLINE[\"linux-lts\"]=\"rw\"\n");
        assert_eq!(
            limine_add(&half, K).unwrap(),
            format!(
                "KERNEL_CMDLINE[default]=\"rw {K}\"\nKERNEL_CMDLINE[\"linux-lts\"]=\"rw {K}\"\n"
            )
        );
    }

    #[test]
    fn limine_reads_the_parameters_from_one_place() {
        let default = "KERNEL_CMDLINE[default]=\"rw root=UUID=1\"\n".to_owned();
        let template = "### Examples:\n#KERNEL_CMDLINE[default]+=quiet splash\n".to_owned();
        let settings = |elsewhere: &[&str]| {
            Some(LimineSource::Settings {
                elsewhere: elsewhere
                    .iter()
                    .map(std::string::ToString::to_string)
                    .collect(),
            })
        };
        assert_eq!(
            limine_plan(&default, std::slice::from_ref(&template), true),
            settings(&[])
        );
        // Nothing said: the tool reads /etc/kernel/cmdline…
        assert_eq!(
            limine_plan("ESP_PATH=/boot\n", std::slice::from_ref(&template), true),
            Some(LimineSource::KernelCmdline)
        );
        // …or copies the running one. A line of ours would replace it whole,
        // `root=` included: never written.
        assert_eq!(limine_plan("ESP_PATH=/boot\n", &[template], false), None);
        // Set by the distribution in another file.
        let other = "KERNEL_CMDLINE[default]+=rw root=UUID=1\nKERNEL_CMDLINE[linux-zen]=rw\nKERNEL_CMDLINE[fallback]=rw\n".to_owned();
        assert_eq!(
            limine_plan("", std::slice::from_ref(&other), true),
            settings(&["default", "linux-zen"])
        );
        assert_eq!(
            limine_plan(&default, &[other], true),
            settings(&["linux-zen"])
        );

        let out = limine_complete("ESP_PATH=/boot", &["default".into(), "linux-zen".into()], K);
        assert_eq!(
            out,
            format!(
                "ESP_PATH=/boot\nKERNEL_CMDLINE[default]+=\"{K}\"\nKERNEL_CMDLINE[\"linux-zen\"]+=\"{K}\"\n"
            )
        );
        assert_eq!(limine_remove(&out, K).unwrap(), "ESP_PATH=/boot\n");
    }

    #[test]
    fn a_command_line_that_lost_its_disk_is_refused() {
        let before = "rw root=UUID=1 quiet";
        assert!(command_line_kept(
            before,
            &format!("quiet rw root=UUID=1 {K}"),
            K
        ));
        assert!(!command_line_kept(before, K, K), "only the new parameter");
        assert!(!command_line_kept(before, before, K), "not added");
        assert!(!command_line_kept(
            before,
            &format!("rw root=UUID=2 quiet {K}"),
            K
        ));
    }

    #[test]
    fn the_active_loader_names_itself() {
        let var = |s: &str| {
            let mut raw = vec![6, 0, 0, 0];
            raw.extend(s.encode_utf16().flat_map(u16::to_le_bytes));
            raw.extend([0, 0]);
            raw
        };
        assert_eq!(
            efi_string(&var("Limine 12.12.0 (x86-64, UEFI)")).unwrap(),
            "limine 12.12.0 (x86-64, uefi)"
        );
        assert_eq!(
            efi_string(&var("systemd-boot 259")).unwrap(),
            "systemd-boot 259"
        );
        assert_eq!(efi_string(&[6, 0]), None);
        assert_eq!(efi_string(&[6, 0, 0, 0]).as_deref(), Some(""));
    }

    #[test]
    fn suse_loader_field() {
        let text = "## Path: System/Bootloader\n# LOADER_TYPE=\"none\"\nLOADER_TYPE=\"grub2-efi\"\nLOADER_TYPE=\"grub2-bls\"\n";
        assert_eq!(os_field(text, "LOADER_TYPE"), "grub2-bls");
        assert_eq!(os_field("ID=nixos\nID_LIKE=x\n", "ID"), "nixos");
        assert_eq!(os_field("", "ID"), "");
    }

    #[test]
    fn loader_entry_options() {
        let text = "title Arch Linux\nlinux /vmlinuz-linux\noptions root=UUID=1 rw quiet\n";
        let out = entry_add(text, K).unwrap();
        assert!(out.ends_with(&format!("options root=UUID=1 rw quiet {K}\n")));
        assert_eq!(entry_add(&out, K), None);
        assert_eq!(entry_remove(&out, K).unwrap(), text);
        assert_eq!(entry_add("title x\nlinux /vmlinuz\n", K), None);
        // Several `options` lines are put end to end by the loader.
        assert_eq!(
            entry_add("options root=UUID=1\noptions rw\ninitrd /i\n", K).unwrap(),
            format!("options root=UUID=1\noptions rw {K}\ninitrd /i\n")
        );
        // Written from Windows; no line break at the end.
        assert_eq!(
            entry_add("title x\r\noptions rw\r\n", K).unwrap(),
            format!("title x\r\noptions rw {K}\r\n")
        );
        assert_eq!(
            entry_add("options rw", K).unwrap(),
            format!("options rw {K}")
        );
        // Twice in the same line (a tool that adds it again): all of them.
        assert_eq!(
            entry_remove(&format!("options {K} rw {K} quiet {K}\n"), K).unwrap(),
            "options rw quiet\n"
        );
    }

    #[test]
    fn kernel_cmdline_file() {
        assert_eq!(
            cmdline_add("root=/dev/sda2 rw\n", K).unwrap(),
            format!("root=/dev/sda2 rw {K}\n")
        );
        assert_eq!(cmdline_add(&format!("rw {K}\n"), K), None);
        assert_eq!(
            cmdline_remove(&format!("rw {K} quiet\n"), K).unwrap(),
            "rw quiet\n"
        );
        // Several lines, comments (mkinitcpio, sdbootutil).
        assert_eq!(
            cmdline_add("root=/dev/sda2\nrw\n# the end\n", K).unwrap(),
            format!("root=/dev/sda2\nrw {K}\n# the end\n")
        );
        assert_eq!(cmdline_add("", K).unwrap(), format!("{K}\n"));
        assert_eq!(
            cmdline_add("# nothing", K).unwrap(),
            format!("# nothing\n{K}\n")
        );
        assert_eq!(
            cmdline_add(&format!("# {K}\nrw\n"), K).unwrap(),
            format!("# {K}\nrw {K}\n")
        );
    }

    #[test]
    fn refind_options() {
        let text =
            "\"Boot with standard options\"  \"root=UUID=1 rw quiet\"\n# comment \"a\" \"b\"\n";
        let out = refind_add(text, K).unwrap();
        assert!(out.starts_with(&format!(
            "\"Boot with standard options\"  \"root=UUID=1 rw quiet {K}\"\n"
        )));
        assert!(out.contains("# comment \"a\" \"b\""));
        assert_eq!(refind_add(&out, K), None);
        assert_eq!(refind_remove(&out, K).unwrap(), text);
    }

    #[test]
    fn only_known_paths_are_editable() {
        assert!(editable_path("/etc/default/grub"));
        assert!(editable_path("/boot/loader/entries/arch.conf"));
        assert!(editable_path("/efi/loader/entries/2024-linux-6.9.conf"));
        assert!(editable_path("/etc/default/limine"));
        assert!(editable_path("/etc/sdboot-manage.conf"));
        for bad in [
            "/boot/loader/entries/../../etc/shadow",
            "/boot/loader/entries/x.conf/../../etc",
            "/boot/loader/entries/.hidden.conf",
            "/boot/loader/entries/sub/x.conf",
            "/etc/passwd",
            "/boot/loader/entries/x.txt",
        ] {
            assert!(!editable_path(bad), "{bad}");
        }
    }
}
