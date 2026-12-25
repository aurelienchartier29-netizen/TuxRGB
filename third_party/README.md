# Bundled third-party sources

## OpenRGB 1.1+ (master) — `third_party/openrgb/`

| | |
|---|---|
| Project | OpenRGB — Open source RGB lighting control |
| Upstream | https://gitlab.com/CalcProgrammer1/OpenRGB (mirror: https://github.com/CalcProgrammer1/OpenRGB) |
| Version | 1.1+: master of 2026-12-22, i.e. tag `release_1.1` (2026-10-16) plus 168 commits |
| Commit | `a4d6ce27d8c031390cefa133e18d0257e3b898f2` (2026-12-22), also in `openrgb.commit` |
| Why master | No release is newer than 1.1, and master only added devices and fixes since, with the same SDK protocol (v6) and settings format. Since the 4.7.0 snapshot (5 commits): MSI Stealth 14Studio A13VF and ASUS ROG Strix SCAR 17 X3D (G733PYV) keyboards, unknown ASUS laptops left alone instead of shown without a layout, the decimal key of the Cooler Master CK351. Since the 4.6.2 snapshot (5 commits): DDR4 SPD EEPROM caching fixed on Linux, the PawnIO Super-IO driver takes the ISA bus mutex (Windows: no clash with other hardware tools), MSI MEG X870E ACE MAX (MS-7E85) IO and M.2 shields with all its headers in one report, Marsback M1. Since the 4.6.1 snapshot (70 commits): the fix for colour updates lost while a controller's thread starts, the MSI Mystic Light 761 controller reworked (Gen1 mode of the ARGB ports, JRGB1 header, hardware effects: B850/X870 boards), ASUS Aura USB mainboards using the effect channels the controller reports (and no more endless wait for a reply), the Gigabyte Super-IO board whitelist checked before probing, PawnIO Super-IO slot selection (Windows), the ENE DRAM names, Logitech G213, ASRock GPU direct mode, Colorful and many other GPUs (ASUS, MSI, Gainward, PowerColor, Sapphire, GALAX, PNY), MSI MAG X870E TOMAHAWK MAX WIFI / B550 TOMAHAWK WIFI / X470 Gaming Pro Carbon, Ducky One, Akko 5075B Plus, Cooler Master CK351, Corsair K70 PRO OPX, Razer Raptor 27, Alienware AW3226Q, ASUS ROG Strix XG32VQ, Fractal Design Scape, Nollie USB CDC, Acer Nitro keyboards (dynamic discovery), a Hungarian translation. Before that: MSI MPG B850 EDGE TI (MS-7E62) IO Shield, MSI B850 Gaming Pro / B850M Gaming / PRO B850-S EVO / PRO B840-P / MEG X870E ACE MAX / Z890 Gaming Plus, Gigabyte Aorus Z370 Ultra Gaming, Framework Desktop ARGB header, many GPUs (ASUS, Gainward, Colorful, ASRock incl. hardware modes), Corsair Void Pro / K70 Pro Mini Wireless / K70 RGB PRO fixes, NZXT Hue 2 rework and Kraken 2024 Plus, Lian Li Uni Hub SL colour fix, Govee rework (per-device protocol and segments, UDP broadcast discovery), Roccat Kone XTD, Razer Basilisk V4 Pro, Cooler Master MK721/CK721, Klipsch ProMedia Lumina, MSI Clutch GM11, Retroid/AYN handhelds, Linux I2C adapters without a PCI parent, a new USB-serial detector class. Release 1.1 itself brought MSI B650M/B850M ARGB, ASUS Aura USB 500-LED Direct mode, ENE DIMM_LED-0103 RAM, the ENE SMBus deadlock fix… TuxRGB still talks to separately installed OpenRGB 1.0 and 1.1 servers. |
| Licence | GPL-2.0-or-later (see `openrgb/LICENSE`) |
| Modifications | Ten small patches, in `patches/` and already applied to the tree. `0001`: each controller's device thread waits for its updates instead of checking for them every millisecond (OpenRGB used about 10 % of a core while idle with six controllers; now next to nothing). `0002`: builds with MinGW-w64 (one line in hueplusplus, Windows only). `0003` (TuxRGB 4.0): HID hot-plug on Linux, where the released hidapi has no hotplug API — a thread sleeps in `poll()` on a kernel/udev uevent socket and runs the HID detectors for a new hidraw node (or unregisters a removed one), with no timer and no full rescan; Windows builds keep hidapi-hotplug. `0004` (TuxRGB 4.0): the Retroid/AYN udev rule was escaped twice in master (printed with backslashes, a line udev cannot read). `0005` (TuxRGB 4.3): detection runs the HID detectors (keyboards, mice, AIO coolers, ARGB hubs, USB motherboard controllers) before the I2C/SMBus scan, so those devices appear without waiting for the RAM and GPU probing, which can take several seconds; the same detectors run, only the order changes. `0006` (TuxRGB 4.6.2): MSI Mystic Light 761 boards forget their setup when the system sleeps (LED counts of the ARGB headers, Gen1 mode of the ports, global RGB switch) and the controller only sent it again when it changed, so after a resume part of the LEDs stayed off until a zone was resized; each request for direct mode (TuxRGB makes one after every resume) now sends all of it again. `0007` (TuxRGB 4.6.2): the server accepts only clients that send the random token TuxRGB started it with (`TUXRGB_SERVER_TOKEN`, first packet `TUXRGB_AUTH`), before anything else is read from them: other users of the machine, sandboxed programs and, on Windows, programs without administrator rights cannot reach the protocol (whose parsing had serious bugs: CVE-2026-18794, CVE-2026-59682, CVE-2026-59683); without the variable the server behaves as upstream, and an unmodified server ignores the packet. `0008` (TuxRGB 4.7): nothing can write to a memory module any more, whatever the detector or the bug: on the system's SMBus, writes to the SPD chips (0x50-0x57), to the commands that lock them (0x30-0x35) and to the power chips of DDR5 modules (0x48-0x4D) are refused, except the page register of a chip that answers as a DDR5 SPD hub, needed to read it. Upstream, the DDR5 detection writes 0 to byte 0x0B of a DDR4 module's SPD when the module does not start with the usual 0x23, or when that byte is misread once, and no kernel driver holds it; `tests/spd-guard.sh` shows it on a simulated bus and checks the guard. `0009` (TuxRGB 4.7.1): the server's threads could miss a request that arrived while they were not waiting for one yet: at the start of a loaded desktop session, one start of TuxRGB out of ten waited six seconds more for its lights, and a colour update missed that way froze its device until the next connection; the signal is now checked under its mutex, a client that leaves is deleted only once none of its requests is left, and a request for a controller that no longer exists is answered as such. `0010` (TuxRGB 4.7.3): a colour update took some twenty system calls in the server (each packet read piece by piece, the acknowledgement in two parts, the same colours sent back to TuxRGB); what has arrived is read in one go, the acknowledgement is one packet, and TuxRGB's own server no longer repeats to TuxRGB the colours it has just been sent — with thousands of LEDs that echo filled the connection and froze every light for a second. Everything else is the unmodified upstream commit (without `.git`). |

TuxRGB does not link OpenRGB: it runs the `openrgb` binary as a
separate, private process (`openrgb --server --server-host 127.0.0.1
--server-port 6743 --noautoconnect --config ~/.config/tuxrgb/openrgb`, with
a new random token in `TUXRGB_SERVER_TOKEN` each time, see patch `0007`) and
talks to it over the OpenRGB SDK protocol (v6, the same in 1.1 and master). This directory is shipped so
that every TuxRGB package that contains an OpenRGB binary also provides its
complete corresponding source code, as required by the GPL.

### Building it by hand

```sh
sudo apt install qt6-base-dev qt6-l10n-tools libhidapi-dev libusb-1.0-0-dev libmbedtls-dev   # Debian/Ubuntu
sudo dnf install qt6-qtbase-devel qt6-linguist hidapi-devel libusb1-devel mbedtls-devel       # Fedora
mkdir build-openrgb && cd build-openrgb
qmake6 ../third_party/openrgb/OpenRGB.pro CONFIG+=release
make -j"$(nproc)"
./openrgb --version
```

`packaging/appimage/build-appimage.sh` does exactly this (or reuses a binary
given through `OPENRGB_BIN=`), and the Flatpak manifest builds the same tree.

### Windows build (since TuxRGB 3.6)

The Windows installer carries OpenRGB built from this same tree, so it gets
the same patches as the AppImage. `scripts/windows/build-openrgb-windows.sh`
cross-compiles everything from Linux with MinGW-w64 (posix threads):

* Qt 5.15.16 LTS (qtbase: Core, Gui, Widgets) from https://github.com/qt/qtbase,
  unmodified;
* Mbed TLS 3.2.1 (the version OpenRGB ships for Windows) from
  https://github.com/Mbed-TLS/mbedtls, unmodified;
* OpenRGB, with `OpenRGB.pro` adjusted on the qmake command line only: no
  MSVC `/utf-8` flag, the architecture given (`QMAKE_TARGET.arch=x86_64`,
  read from Visual Studio otherwise), Mbed TLS and libusb linked from the
  MinGW builds, a `comsupp.cpp` standing in for MSVC's `comsupp.lib`, and
  `<Windows.h>`-style header names mapped to MinGW's lower-case headers.

libusb 1.0.27, hidapi (hotplug) and PawnIOLib are the prebuilt DLLs OpenRGB
ships in `openrgb/dependencies` (plain C interfaces). Like the official
OpenRGB build, the hidapi DLL needs the Visual C++ runtime
(`vcruntime140.dll`), present on most Windows installations.

```sh
sudo apt install g++-mingw-w64-x86-64-posix cmake ninja-build qt6-l10n-tools
scripts/windows/build-openrgb-windows.sh      # about 1 h the first time (Qt), then minutes
```

The result goes to `build/openrgb-windows/`, which
`scripts/windows/build-windows.sh` puts in the installer.

### Refreshing the tree

`third_party/fetch-openrgb.sh [commit|branch|tag]` replaces
`third_party/openrgb/` with a fresh copy (default: the pinned commit;
`master` for the very latest devices). Then rebuild the AppImage: the build
script regenerates `data/udev/60-openrgb.rules` from the new binary (the
rules are compiled into TuxRGB so the password dialog opens instantly).
Check that the helper still accepts every generated rule:

```sh
cargo test -p tuxrgb-helper
```

## Material Symbols Rounded — `crates/tuxrgb/assets/fonts/`

Subset (≈100 glyphs) of Google's Material Symbols Rounded, Apache-2.0,
generated by `scripts/gen-icon-font.py` (instructions inside the script).
