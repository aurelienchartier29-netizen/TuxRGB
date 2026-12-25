#!/usr/bin/env python3
"""Run after every dependency change:  python3 scripts/gen-third-party.py

Regenerates, from Cargo.lock:
* crates/tuxrgb/assets/third_party.tsv, shown in the app under Réglages →
  Crédits & licences (only the crates of the Linux x86_64 build);
* packaging/flatpak/cargo-sources.json, the crates a Flatpak build downloads
  beforehand (what flatpak-builder-tools' flatpak-cargo-generator.py writes).

    python3 scripts/gen-third-party.py --check    # both up to date?
"""

import json
import pathlib
import subprocess
import sys
import tomllib

ROOT = pathlib.Path(__file__).resolve().parent.parent
CREDITS = ROOT / "crates/tuxrgb/assets/third_party.tsv"
SOURCES = ROOT / "packaging/flatpak/cargo-sources.json"


def credits() -> str:
    meta = json.loads(
        subprocess.check_output(
            [
                "cargo", "metadata", "--format-version", "1", "--locked",
                "--filter-platform", "x86_64-unknown-linux-gnu",
            ],
            cwd=ROOT,
        )
    )
    members = set(meta["workspace_members"])
    nodes = {n["id"]: n for n in meta["resolve"]["nodes"]}
    packages = {p["id"]: p for p in meta["packages"]}

    # Walk normal + build dependencies from the workspace members.
    seen, stack = set(), list(members)
    while stack:
        pid = stack.pop()
        if pid in seen:
            continue
        seen.add(pid)
        for dep in nodes[pid]["deps"]:
            kinds = {k["kind"] for k in dep["dep_kinds"]}
            if kinds - {"dev"}:
                stack.append(dep["pkg"])

    rows = []
    for pid in seen - members:
        p = packages[pid]
        rows.append(
            (
                p["name"],
                p["version"],
                (p.get("license") or p.get("license_file") or "voir dépôt").replace("/", " OR "),
                p.get("repository") or "",
            )
        )
    rows.sort(key=lambda r: (r[0].lower(), r[1]))
    lines = ["# name\tversion\tlicense\trepository"]
    lines += ["\t".join(r) for r in rows]
    return "\n".join(lines) + "\n"


def sources() -> str:
    out = []
    for p in tomllib.loads((ROOT / "Cargo.lock").read_text())["package"]:
        if not p.get("source", "").startswith("registry+"):
            continue
        crate, sha = f"{p['name']}-{p['version']}", p["checksum"]
        out.append(
            {
                "type": "archive",
                "archive-type": "tar-gzip",
                "url": f"https://static.crates.io/crates/{p['name']}/{crate}.crate",
                "sha256": sha,
                "dest": f"cargo/vendor/{crate}",
            }
        )
        out.append(
            {
                "type": "inline",
                "contents": json.dumps({"package": sha, "files": {}}),
                "dest": f"cargo/vendor/{crate}",
                "dest-filename": ".cargo-checksum.json",
            }
        )
    out.append(
        {
            "type": "inline",
            "contents": '[source.vendored-sources]\ndirectory = "cargo/vendor"\n\n'
            '[source.crates-io]\nreplace-with = "vendored-sources"\n',
            "dest": "cargo",
            "dest-filename": "config",
        }
    )
    return json.dumps(out, indent=4)


def main():
    old = []
    for path, text in ((CREDITS, credits()), (SOURCES, sources())):
        if path.read_text() == text:
            continue
        old.append(str(path.relative_to(ROOT)))
        if "--check" not in sys.argv:
            path.write_text(text)
    if "--check" in sys.argv and old:
        sys.exit("à refaire (scripts/gen-third-party.py) : " + ", ".join(old))
    print("à jour" if not old else "refait : " + ", ".join(old))


if __name__ == "__main__":
    main()
