# Changelog

This project uses [semantic versioning](https://semver.org/).

One caveat is that this project is still young, so some smaller breaking changes can be expected between updates, especially in newer API's.

<!--
  ### Added
  ### Changed
  ### Deprecated
  ### Removed
  ### Fixed
  ### Security
 -->

## [0.4.1 with TuxRGB's changes]

This copy is 0.4.1 with these changes (each is marked "TuxRGB patch" in the
code):

- OpenRGB 1.0 final and later: new flag bits, device types and matrix maps are
  read instead of refused.
- `LedPipe`: a connection for colours only, the packets of a frame written
  together, acknowledges read as they come (SDK 6).
- `connect_to_with_token`: the token TuxRGB's own server wants before anything
  else; that server is only asked for what TuxRGB needs.
- Servers older than SDK 6 can be connected to again: they acknowledge
  nothing, not even the request for their version, which was waited for.
- Announcements of a new list of devices are noted, other notifications are
  skipped without an allocation; packets have a maximum size, slow controllers
  are given five seconds to answer, malformed data are errors, not panics.

## [0.4.1]

### Changed

- Improved performance of `CommandGroup::execute()`.


## [0.4.0] - Update to SDK version 6

### Added
- Support for OpenRGB 1.0 with SDK version 6

## [0.3.0]

### Added

- `ControllerMode` and `ControllerModeBuilder` to access and configure controller modes (#14).
- Added `Led` struct and API to access controller LEDs.
- [internal] Added (basic) plugin API
  - Added OpenRGBEffects plugin support
- [internal] Added more lints

### Changed

- Breaking: changed `Segment::segment_id() -> Segment::id()`
- Breaking: change `Zone::get_all_segments() -> Zone::segment_iter()`


## Fixed

- `Controller::init()` sets the brightness to max value. Some controllers were initialised with a brightness of 0 before.

## [0.2.1]

### Added

- Addded more documentation

### Changed

- Use `Into<Color>` for methods that used to take a `Color`
- Remove `async_trait` dependency

## [0.2.0]

### Changed

- Breaking: change `Command` struct and method names to be more consistent.
- Breaking: replaced `data()` method by several methods that return that data instead.
  - ie `Controller::data().name()` -> `Controller::name()`
- Most methods now take a `impl Iterator<Item = Color>`

### Fixed

- Fix some broken links in docs

## [0.1.0]

### Changed

- Changed the way parsing works. In short, the entire message is read to a buffer and then parsed, as opposed to being read byte-by-byte from stream.

## [0.1.0]

### Changed

- Changed the way parsing works. In short, the entire message is read to a buffer and then parsed, as opposed to being read byte-by-byte from stream.

Initial version, see the [original repo](https://github.com/nicoulaj/openrgb-rs) for the full history.

## TuxRGB vendored patch (on top of 0.4.1)

- Flags: unknown bits are ignored (`FlagSet::new_truncated`) instead of failing
  the session; OpenRGB 1.0 final sends new controller/zone flags.
- `DeviceType`: added OpenRGB 1.0 types (Storage = 14 … Monitor = 20,
  Unknown = 21); unknown values map to `Unknown`.
- `Controller::set_controllable_mode`: picks the mode the way OpenRGB does
  (`Direct`, then `Custom`, then `Static`, per-LED or mode-specific colours)
  and sends it once with the maximum hardware brightness. Upstream sent the
  max-brightness mode and then the original mode again, which restored a low
  hardware brightness.
- Added `Controller::controllable_mode`, `Controller::apply_mode` and
  `ModeData::set_colors` (single-colour devices driven through their mode
  colour).
- Packets announcing more than 64 MiB are rejected instead of being
  allocated (a desynchronised stream could ask for up to 4 GiB).
- Server notifications that nobody waits for (one `RGBControllerSignalUpdate`
  per controller and frame on SDK v6) are discarded through a reused buffer
  instead of one allocation each. `DeviceListUpdated` and controller layout
  changes (zones, segments, hidden devices) set a flag read with
  `OpenRgbClient::take_device_list_updated`.
- Added `OpenRgbClient::get_controller_ids` (SDK v6, cheap list probe).
- `rescan_devices` only waits for the server to accept the request (upstream
  failed on the acknowledgement and printed to stdout).
- `get_controller_count` returns an error instead of panicking on SDK v6.
- `TCP_NODELAY` on the SDK socket (small LED packets leave at once).
- Added `LedPipe` / `PipeAck`: LED and mode-colour updates on a connection
  of their own, written without waiting, with the acknowledges read by a
  separate task. TuxRGB keeps one packet in flight per controller, so a slow
  SMBus / I2C controller no longer holds the others back.
- Responses are awaited 5 s instead of 1 s: the server answers a request for
  a controller after that controller's write in progress, which takes more
  than a second on slow hardware.
- Added `Zone::matrix_map` and `MatrixMapData::{width, height, cells}`: the
  key layout of matrix zones (keyboards), for TuxRGB's per-LED editor and
  canvas (3.7).
- Added `LedPipe::list_signal`: a `tokio::sync::Notify` woken by the pipe's
  reader task when the server announces a new device list, so hot-plugged
  devices are taken in at once instead of at the next poll (4.0).
- Added `OpenRgbClient::connect_to_with_token` and
  `LedPipe::connect_with_token` (4.6.2): the first packet carries the token
  TuxRGB's own OpenRGB server was started with (packet `TUXRGB_AUTH`,
  ID 0x54785247, see TuxRGB's OpenRGB patch 0007); that server disconnects
  clients without it. An unmodified server ignores the packet.
