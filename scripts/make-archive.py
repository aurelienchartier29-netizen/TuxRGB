#!/usr/bin/env python3
"""Packs the TuxRGB project into TuxRGB_FullProject.zip.

Includes sources, vendored/third-party sources, packaging, docs and the
prebuilt AppImage and Windows installer in dist/. Build outputs (target/,
build/) are excluded. A version that is not ready is not packed (see
`unready`).

Usage: python3 scripts/make-archive.py [output.zip]
"""

import os
import pathlib
import stat
import subprocess
import sys
import tomllib
import zipfile

ROOT = pathlib.Path(__file__).resolve().parent.parent
OUT = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else ROOT.parent / "TuxRGB_FullProject.zip"
EXCLUDED_DIRS = {"target", "build", "build-flatpak", ".flatpak-builder", "__pycache__", ".git"}
PREFIX = "TuxRGB"
# Already-compressed payloads are stored as is.
STORED = {".AppImage", ".exe", ".ico", ".png", ".jpg", ".ttf", ".zip", ".gz", ".bz2", ".xz"}
# What the programs in dist/ are made from.
SOURCES = ["Cargo.toml", "Cargo.lock", "crates", "vendor", "data", "packaging", "third_party/patches"]


def unready() -> list[str]:
    """What is still to be done before this version is published."""
    version = tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    todo = []

    def says(path: str, text: str):
        file = ROOT / path
        if not file.exists() or text not in file.read_text():
            todo.append(f"{path} : {text!r} absent")

    says("Cargo.lock", f'name = "tuxrgb"\nversion = "{version}"')
    says("packaging/windows/tuxrgb.nsi", f'!define VERSION "{version}"')
    says("packaging/windows/tuxrgb.nsi", f'!define VERSION_NUM "{version}.0"')
    says("packaging/windows/LIRE-MOI-Windows.txt", f"TuxRGB {version} pour Windows")
    says("data/io.github.tuxrgb.TuxRGB.metainfo.xml", f'<release version="{version}"')
    says(f"docs/notes-de-version/{version}.md", f"TuxRGB {version}")
    commit = (ROOT / "third_party/openrgb.commit").read_text().strip()
    says("third_party/README.md", commit)
    says("third_party/fetch-openrgb.sh", commit)
    says("crates/tuxrgb-openrgb/src/lib.rs", commit[:7])
    expected = {f"TuxRGB-{version}-x86_64.AppImage", f"TuxRGB-{version}-Windows-Setup.exe"}
    built = {p.name for p in (ROOT / "dist").iterdir() if p.suffix in (".AppImage", ".exe")}
    todo += [f"dist/{name} manque" for name in sorted(expected - built)]
    todo += [f"dist/{name} est d'une autre version" for name in sorted(built - expected)]
    files = [f for s in SOURCES for f in [ROOT / s, *(ROOT / s).rglob("*")] if f.is_file()]
    newest = max(files, key=lambda f: f.stat().st_mtime)
    todo += [
        f"dist/{name} est plus ancien que {newest.relative_to(ROOT)}"
        for name in sorted(expected & built)
        if (ROOT / "dist" / name).stat().st_mtime < newest.stat().st_mtime
    ]
    lists = [sys.executable, ROOT / "scripts/gen-third-party.py", "--check"]
    lists = subprocess.run(lists, capture_output=True, text=True)
    if lists.returncode:
        todo.append(lists.stderr.strip())
    return todo


def main():
    if todo := unready():
        sys.exit("Pas prêt :\n- " + "\n- ".join(todo))
    count = 0
    with zipfile.ZipFile(OUT, "w", compression=zipfile.ZIP_DEFLATED, compresslevel=9) as z:
        for dirpath, dirnames, filenames in os.walk(ROOT):
            rel_dir = pathlib.Path(dirpath).relative_to(ROOT)
            dirnames[:] = sorted(d for d in dirnames if d not in EXCLUDED_DIRS)
            for name in sorted(filenames):
                path = pathlib.Path(dirpath) / name
                if path.is_symlink() and not path.exists():
                    continue
                arcname = f"{PREFIX}/{rel_dir / name}" if str(rel_dir) != "." else f"{PREFIX}/{name}"
                info = zipfile.ZipInfo.from_file(path, arcname)
                # Keep the executable bit (scripts, AppImage) for unzip on Linux.
                mode = path.stat().st_mode
                info.external_attr = (stat.S_IFREG | (mode & 0o777)) << 16
                compress = zipfile.ZIP_STORED if path.suffix in STORED else zipfile.ZIP_DEFLATED
                info.compress_type = compress
                with open(path, "rb") as f:
                    z.writestr(info, f.read(), compress_type=compress, compresslevel=9)
                count += 1
    size = OUT.stat().st_size / (1024 * 1024)
    print(f"{OUT}: {count} files, {size:.1f} MiB")


if __name__ == "__main__":
    main()
