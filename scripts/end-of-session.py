#!/usr/bin/env python3
"""The end of a session, for real: are the LEDs off, is everything gone?

A `systemd --user` of its own, a headless Weston as the desktop, TuxRGB
started with the session (autostart) from its AppImage. Then the session is
stopped the way KDE Plasma does it just before it asks for the shutdown:
systemd tells every program of TuxRGB's group to stop, the one that holds the
AppImage's files included. A fake WLED lamp notes the last colour it got.
(Up to 4.7.1, the lamp stayed lit three times out of four.)

    sudo python3 scripts/end-of-session.py TuxRGB-4.7.2-x86_64.AppImage [times]

Needs systemd, dbus-daemon, weston and fuse3. The session is the one of the
user who typed `sudo`. Everything happens in a folder of /tmp and in a mount
namespace of its own: the system's /run and /sys/fs/cgroup are left alone.
"""

import json
import os
import pathlib
import shutil
import socket
import subprocess
import sys
import tempfile
import threading
import time

LEDS = 60
OWN_MOUNTS = "TUXRGB_TEST_OWN_MOUNTS"
UNIT = "app-io.github.tuxrgb.TuxRGB@autostart.service"
UID = int(os.environ.get("SUDO_UID", 0))
GID = int(os.environ.get("SUDO_GID", 0))
RUNTIME = pathlib.Path(f"/run/user/{UID}")
GROUP = pathlib.Path("/sys/fs/cgroup/tuxrgb-test")
UNITS = {
    "dbus.socket": """[Socket]
ListenStream=%t/bus
ExecStartPost=-/usr/bin/systemctl --user set-environment DBUS_SESSION_BUS_ADDRESS=unix:path=%t/bus
""",
    "dbus.service": """[Unit]
Requires=dbus.socket
[Service]
Type=notify
NotifyAccess=main
ExecStart=/usr/bin/dbus-daemon --session --address=systemd: --nofork --nopidfile --systemd-activation
Slice=session.slice
""",
    "desktop.service": """[Unit]
PartOf=graphical-session.target
Before=graphical-session.target
[Service]
ExecStart=/usr/bin/weston --backend=headless --socket=wayland-test --idle-time=0
Slice=session.slice
""",
    # What plasma-workspace.target does.
    "desktop.target": """[Unit]
Requires=desktop.service
After=desktop.service
Wants=xdg-desktop-autostart.target
BindsTo=graphical-session.target
Before=graphical-session.target xdg-desktop-autostart.target
""",
}


class Lamp(threading.Thread):
    """A WLED lamp (DDP): the brightest channel of the last colours."""

    def __init__(self):
        super().__init__(daemon=True)
        self.socket = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
        self.socket.bind(("127.0.0.1", 0))
        self.port = self.socket.getsockname()[1]
        self.last = 0
        self.start()

    def run(self):
        while True:
            packet = self.socket.recv(2048)
            if len(packet) > 10:
                self.last = max(packet[10:])


def programs(image):
    """What still runs of the AppImage: TuxRGB, OpenRGB, the mount."""
    found = []
    for p in pathlib.Path("/proc").glob("[0-9]*"):
        try:
            exe = os.readlink(p / "exe")
        except OSError:
            continue
        if exe == str(image) or exe.startswith("/tmp/.mount_"):
            found.append(f"{p.name} {pathlib.Path(exe).name}")
    return found


def give(path):
    """`path` and what is in it, to the user."""
    for f in [path, *path.rglob("*")]:
        os.chown(f, UID, GID, follow_symlinks=False)


def end(group):
    """Ends what is left in a control group, and removes it."""
    if not group.exists():
        return
    (group / "cgroup.kill").write_text("1")
    for _ in range(100):
        if "populated 0" in (group / "cgroup.events").read_text():
            break
        time.sleep(0.05)
    for inside in sorted((d for d in group.rglob("*") if d.is_dir()), reverse=True):
        inside.rmdir()
    group.rmdir()


def session(image, folder):
    home = folder / "home"
    units, config = home / ".config/systemd/user", home / ".config/tuxrgb"
    for d in (units / "sockets.target.wants", home / ".config/autostart", config):
        d.mkdir(parents=True)
    for name, text in UNITS.items():
        (units / name).write_text(text)
    (units / "sockets.target.wants/dbus.socket").symlink_to("../dbus.socket")
    lamp = Lamp()
    (config / "onboarding.toml").write_text(
        'completed = true\ncompleted_with = "4.7.0"\nhardware_configured = true\nskipped_hardware = false\n'
    )
    wled = {"name": "Lamp", "host": "127.0.0.1", "port": lamp.port, "leds": LEDS}
    (config / "config.json").write_text(
        json.dumps(
            {
                "effect": "RainbowWave",
                "show_demo_devices": False,
                "updates": {"auto_check": False},
                "network": {"wled": [wled]},
            }
        )
    )
    (home / ".config/autostart/io.github.tuxrgb.TuxRGB.desktop").write_text(
        f'[Desktop Entry]\nType=Application\nName=TuxRGB\nExec="{image}" --minimized\n'
    )
    env = {
        "HOME": str(home),
        "XDG_RUNTIME_DIR": str(RUNTIME),
        "PATH": os.environ["PATH"],
        "WAYLAND_DISPLAY": "wayland-test",
        # No shutdown is announced here: only the end of the session.
        "DBUS_SYSTEM_BUS_ADDRESS": "unix:path=/nonexistent",
    }
    # A group of its own, which the user may divide (like user@1000.service).
    end(GROUP)
    GROUP.mkdir()
    for f in (GROUP, GROUP / "cgroup.procs", GROUP / "cgroup.subtree_control"):
        os.chown(f, UID, GID)
    give(folder)

    def as_the_user():
        (GROUP / "cgroup.procs").write_text(str(os.getpid()))
        os.setgroups([])
        os.setgid(GID)
        os.setuid(UID)

    manager = subprocess.Popen(
        ["/usr/lib/systemd/systemd", "--user"],
        env=env,
        stdout=subprocess.DEVNULL,
        stderr=subprocess.DEVNULL,
        preexec_fn=as_the_user,
    )
    bus = {**env, "DBUS_SESSION_BUS_ADDRESS": f"unix:path={RUNTIME}/bus"}

    def systemctl(*args):
        return subprocess.run(
            ["systemctl", "--user", *args],
            env=bus,
            user=UID,
            group=GID,
            extra_groups=[],
            capture_output=True,
            text=True,
        ).stdout.strip()

    def wait(test, seconds):
        end = time.time() + seconds
        while time.time() < end and not test():
            time.sleep(0.05)
        return test()

    try:
        wait(lambda: systemctl("is-system-running") in ("running", "degraded"), 10)
        systemctl("start", "--no-block", "desktop.target")
        if not wait(lambda: lamp.last > 0, 40):
            units = systemctl("status", "--no-pager", "--lines=20", UNIT, "desktop.service")
            log = home / ".local/state/tuxrgb/tuxrgb.log"
            return False, "\n".join(
                ["the lamp was never lit", units, log.read_text() if log.exists() else ""]
            )
        time.sleep(2)
        since = time.time()
        systemctl("stop", "--no-block", "graphical-session.target")
        gone = wait(lambda: not programs(image), 12)
        took = time.time() - since
        result = systemctl("show", UNIT, "-p", "Result", "--value")
        dark = lamp.last == 0
        return dark and gone and result == "success", (
            f"lamp {'off' if dark else 'LIT'}, result: {result}, "
            + (f"all gone after {took:.1f} s" if gone else f"STILL THERE: {programs(image)}")
        )
    finally:
        systemctl("exit")
        try:
            manager.wait(15)
        except subprocess.TimeoutExpired:
            manager.kill()
        end(GROUP)


def main():
    if len(sys.argv) < 2 or os.geteuid() != 0:
        sys.exit(__doc__)
    if OWN_MOUNTS not in os.environ:
        os.environ[OWN_MOUNTS] = "1"
        command = ["unshare", "--mount", "--propagation", "private"]
        os.execvp(command[0], [*command, sys.executable, *sys.argv])
    image = pathlib.Path(sys.argv[1]).resolve()
    times = int(sys.argv[2]) if len(sys.argv) > 2 else 5
    for command in (
        ["mount", "-t", "cgroup2", "none", "/sys/fs/cgroup"],
        ["mount", "-t", "tmpfs", "tmpfs", "/run"],
    ):
        subprocess.run(command, check=True)
    os.makedirs("/run/systemd/system")
    RUNTIME.mkdir(parents=True)
    RUNTIME.chmod(0o700)
    os.chown(RUNTIME, UID, GID)
    failed = 0
    for n in range(times):
        folder = pathlib.Path(tempfile.mkdtemp(prefix="tuxrgb-session-"))
        good, what = session(image, folder)
        failed += not good
        print(f"{'ok  ' if good else 'FAIL'} {n + 1}/{times}: {what}", flush=True)
        shutil.rmtree(folder, ignore_errors=True)
    sys.exit(1 if failed else 0)


if __name__ == "__main__":
    main()
