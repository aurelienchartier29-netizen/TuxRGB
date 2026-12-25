//! Everything that can happen to the application.

use super::*;

#[derive(Clone, Debug)]
pub enum Message {
    // Navigation & windows
    Navigate(Page),
    ShowSettings(SettingsView),
    /// A category of the Settings page (opens the page if needed).
    OpenSettings(SettingsSection),
    WindowOpened(window::Id),
    Maximize(window::Id),
    /// This window has been drawn for a few seconds (see `gpu_guard`).
    GpuOk(window::Id),
    Noop,
    /// Own title bar (Linux): move the window (pressed on the bar).
    WindowDrag,
    /// Own title bar: resize from an edge or a corner.
    WindowDragResize(window::Direction),
    WindowMinimize,
    WindowToggleMaximize,
    /// The window changed size (maximised or not: asked to the system).
    WindowResized,
    WindowMaximized(bool),
    WindowFullscreen(bool),
    /// TuxRGB's own title bar, or the desktop's (next window).
    SetOwnTitlebar(bool),
    SetRoundedCorners(bool),
    WindowCloseRequested(window::Id),
    /// The close button of TuxRGB's own title bar.
    WindowCloseButton,
    WindowClosed(window::Id),
    /// Every [`TRAY_TRIM_PERIOD`] while the window is closed.
    TrimMemoryQuietly,
    WindowFocus(bool),
    ForceExit,
    Quit,
    Tick(Instant),
    // Background services
    Service(ServiceEvent),
    // Effects
    SelectEffect(EffectKind),
    SetParam(EffectKind, &'static str, ParamValue),
    ResetParams(EffectKind),
    OpenPicker(EffectKind, &'static str),
    ClosePicker,
    PickerChanged(Rgb),
    HexInput(String),
    SetBrightness(f32),
    /// Global saturation, 0–2 (0–200 %).
    SetSaturation(f32),
    SetOutput(bool),
    // Devices & canvas
    /// A canvas item (device or fan of a split header) picked.
    CanvasSelect(Option<Target>),
    CanvasMove(Target, Placement),
    CanvasDragEnd,
    ResizeSelected(f32),
    /// Orientation of the selected item, in degrees clockwise (any angle,
    /// from the rotation slider).
    SetRotation(f32),
    /// Mirrors the selected item (LED order reversed).
    MirrorSelected,
    /// The channels (zones) of a device are separate canvas items, or not.
    SetSeparateChannels(DeviceKey, bool),
    /// Shows / hides a canvas item (device or fan key); it stays connected
    /// and lit by the effect.
    ToggleHidden(DeviceKey),
    /// Leaves a device to one of its own effects (`None`: TuxRGB's).
    SetHardwareMode(DeviceKey, Option<String>),
    // Network lights
    NetBrand(Brand),
    NetHost(String),
    NetLeds(String),
    /// Checks the address typed in, then adds the light (or offers to pair
    /// it).
    NetAddManual,
    NetProbed(Result<NetLight, String>),
    /// Adds a light found by the search (pairs it first if it asks).
    NetAdd(NetLight),
    NetPaired(Result<NetLight, String>),
    NetRemove(Brand, String),
    /// Hue entertainment areas instead of the lights one by one.
    NetHueEntertainment(bool),
    /// Looks for lights of every brand on the local network.
    NetSearch,
    NetFound(Vec<NetLight>),
    /// RAM lighting (prudence: off by default).
    SetSmbusLighting(bool),
    /// SMBus motherboard lighting (off by default).
    SetSmbusMotherboard(bool),
    /// Mode jeu on or off (see `Config::game_mode`).
    SetGameMode(bool),
    /// Brightness of one device (4.1), `0..=1`.
    SetDeviceBrightness(DeviceKey, f32),
    /// Tab of the selected device's sheet.
    SetDeviceTab(DeviceTab),
    /// AI effects (4.2): switch the model on / off.
    AiEnable,
    AiDisable,
    AiInstalled(Result<bool, String>),
    /// Open / close the creation panel.
    AiCreate(bool),
    AiPrompt(String),
    /// Make an effect from the description.
    AiGenerate,
    /// Make one from an idea of TuxRGB's.
    AiSurprise,
    /// Make one from this description (the ideas under the field).
    AiTry(String),
    /// Another take on an AI effect's description.
    AiRegenerate(u32),
    /// `replace`: the effect regenerated (`None`: a new one).
    AiGenerated {
        prompt: String,
        replace: Option<u32>,
        result: AiResult,
    },
    AiSelect(u32),
    AiRename(u32, String),
    AiDelete(u32),
    AiUndoDelete,
    /// A part of a device plays an AI effect (a copy of its settings).
    SetOwnAi(DeviceKey, usize, usize, u32),
    /// "Quoi de neuf": closed (`true`: and open the AI creation).
    WhatsNewDone(bool),
    ToggleDevice(DeviceKey, bool),
    /// Text typed in the LED-count field of a resizable zone.
    ZoneSizeInput(DeviceKey, usize, String),
    /// Gives every empty ARGB zone a working default LED count.
    AutoConfigureZones,
    /// Opens the Devices page on the first device with an empty ARGB zone.
    ShowUnsizedZone,
    /// − / + buttons next to that field.
    ZoneSizeStep(DeviceKey, usize, i64),
    /// Sends the new size to OpenRGB.
    ApplyZoneSize(DeviceKey, usize),
    Identify(u32),
    /// Per-zone / per-fan lighting: one part of a zone (fan of a header,
    /// or the whole zone) follows the effect, takes a colour or is dark.
    SetPartLighting(DeviceKey, usize, usize, PartLighting),
    /// How many fans (equal parts) a zone carries.
    SetZoneParts(DeviceKey, usize, usize),
    /// LED count of one fan of a split header (its neighbour takes the
    /// difference).
    SetPartSize(DeviceKey, usize, usize, usize),
    /// The same lighting on every zone and fan of a device.
    SetDeviceLighting(DeviceKey, PartLighting),
    /// Flashes one part of a zone (find which fan is which).
    IdentifyPart(DeviceKey, usize, usize),
    /// Flashes a whole zone (which header is which).
    IdentifyZone(DeviceKey, usize),
    /// A part (zone `usize::MAX`: the whole device) plays an effect of its
    /// own, independent from the global one (TuxRGB 3.1).
    SetOwnEffect(DeviceKey, usize, usize, EffectKind),
    /// A setting of a part's own effect.
    SetOwnParam(DeviceKey, usize, usize, &'static str, ParamValue),
    /// Every device, zone and fan follows the global effect again (fans
    /// stay split, sizes kept).
    FollowGlobalEverywhere,
    /// Opens / closes the own-effect settings of a part.
    OpenOwnEditor(DeviceKey, usize, usize),
    /// Opens / closes the picker of a colour of a part's own effect.
    OpenOwnPicker(DeviceKey, usize, usize, &'static str),
    /// That picker finished collapsing.
    OwnPickerHidden,
    /// Opens / closes the colour picker of a part.
    OpenPartPicker(DeviceKey, usize, usize),
    /// A part's colour picker finished collapsing.
    PartPickerHidden,
    // Per-LED editor (3.7)
    /// Opens the editor of a device (`None`: back to the devices).
    OpenLedEditor(Option<DeviceKey>),
    SetLedTool(crate::ui::led_editor::LedTool),
    /// LEDs of the edited device touched by the brush (or a quick
    /// selection): painted, or given back to the effect.
    LedPaint(Vec<usize>),
    /// End of a brush stroke.
    LedPaintEnd,
    SetLedPaintEnabled(bool),
    /// Every LED of the edited device back to the effect.
    ClearLedPaint,
    ToggleLedPicker,
    LedPickerHidden,
    SetKeyLabels(crate::ui::led_editor::KeyLabels),
    ResetLayout,
    Rescan,
    RestartEngine,
    SetDemoDevices(bool),
    // Hardware displays (AIO screens, digital displays)
    /// Driven by TuxRGB or left alone.
    DisplayEnabled(String, bool),
    DisplayContent(String, crate::displays::Content),
    /// Adds / removes a value shown (the order of the choice is kept).
    DisplayMetric(String, crate::displays::Metric),
    DisplayText(String, String),
    DisplayImagePath(String, String),
    /// Opens the file chooser for a display's picture.
    DisplayPickImage(String),
    DisplayImagePicked(String, Option<std::path::PathBuf>),
    /// Refresh period, seconds.
    DisplayInterval(String, f32),
    /// Seconds each set of values stays (more values than fit at once).
    DisplayCycle(String, f32),
    DisplayBrightness(String, f32),
    DisplayRotation(String, u16),
    DisplayAlarm(String, bool),
    DisplaysFahrenheit(bool),
    DisplaysFollowLighting(bool),
    DisplaysRescan,
    /// Ventilation page.
    FanMode(String, crate::fans::FanMode),
    FanFixed(String, u8),
    FanSource(String, String),
    FanPreset(String, &'static str),
    /// A point of a curve dragged: (fan, index, (°C, %)).
    FanPoint(String, usize, (u8, u8)),
    /// Renaming a fan: started (`Some`) / text typed / done (`None`).
    FanRename(Option<String>),
    FanRenameInput(String),
    FanIdentify(String),
    FansRescan,
    /// Linux: installs the fan service (Polkit); Windows: administrator mode.
    FansEnable,
    FansEnableDone(Result<HelperReport, HelperError>),
    /// Manettes page (4.6): light of the Xbox / HOME button (controller
    /// key, 0–1).
    ControllerButton(String, f32),
    /// A player light switched (controller key, light 1–4).
    ControllerPlayer(String, u8),
    ControllersFollowLighting(bool),
    /// A wired Xbox controller driven by TuxRGB itself, or given back to
    /// xpad (controller key).
    ControllerDrive(String, bool),
    ControllersRescan,
    /// Opens the Devices page on this device (a controller's light bar).
    ShowDevice(tuxrgb_core::DeviceKey),
    // Settings
    SetThemeMode(ThemeMode),
    SetAccentSource(AccentSource),
    SetCustomAccent(Rgb),
    SetVariant(SchemeVariant),
    SetMotion(MotionPref),
    SetAnimationSpeed(f32),
    SetTransitions(bool),
    /// LED colour correction (Réglages → Couleurs des LED).
    LedColorEnabled(bool),
    LedGamma(f32),
    LedColorReset,
    /// White balance: the item set (its LEDs in white, the others off), or
    /// `None` to stop.
    WhiteSelect(Option<WhiteItem>),
    /// Weight of one channel (0 red, 1 green, 2 blue) of the item set.
    WhiteChannel(usize, f32),
    /// The item set goes back to the common white (or its default).
    WhiteReset,
    /// The RAM sticks are set together.
    WhiteLinkRam(bool),
    SetLanguage(LanguagePref),
    /// Material or glass (4.5): switched live, behind a whole-window fade.
    SetUiStyle(UiStyle),
    /// Transparency of the glass, 0 (frosted) to 1 (clear); eased.
    SetGlassTransparency(f32),
    SetFps(u32),
    SetRenderer(RendererPref),
    SetAutostart(bool),
    AutostartDone(Result<(), String>),
    SetStartMinimized(bool),
    SetCloseToTray(bool),
    SetTurnOffOnExit(bool),
    SetLedsOffWithScreen(bool),
    /// Linux: inactivity delay where the screens' state is unknown.
    #[cfg(target_os = "linux")]
    SetScreenIdleMinutes(f32),
    SetServerKind(ServerKind),
    ShowLicense(Option<License>),
    OpenUrl(String),
    // Hardware access
    RunDiagnostics,
    DiagnosticsDone(Diagnostics),
    FindingsDone(privileges::Findings),
    /// Builds the hardware report, copies it and saves it to a file.
    CopyReport,
    ReportReady(String),
    StartHardwareSetup,
    RulesReady(String),
    HardwareSetupDone(Result<HelperReport, HelperError>),
    /// Kernel-side SMBus fix (acpi_enforce_resources=lax, spd5118).
    EnableSmbus,
    SmbusDone(Result<HelperReport, HelperError>),
    AskResetAccess(bool),
    ConfirmResetAccess,
    ResetAccessDone(Result<HelperReport, HelperError>),
    // Onboarding wizard
    WizardNext,
    WizardBack,
    WizardSkipAccess,
    WizardFinish,
    WizardAutostart(bool),
    /// Devices step: LEDs of one fan (every header).
    WizardFanLeds(usize),
    /// Devices step: fans on one ARGB header of the motherboard.
    WizardHeaderFans(DeviceKey, usize, usize),
    /// Devices step: sizes every ARGB header of the motherboard for its
    /// fans and splits it into them, in one click.
    WizardConfigureFans,
    /// Devices step: "is everything controlled?".
    WizardDevicesAnswer(Option<DevicesAnswer>),
    /// Devices step: restarts the computer; the wizard comes back to this
    /// step afterwards.
    WizardReboot,
    WizardRebootFailed(String),
    // Developer screenshot tour
    TourStep(usize),
    TourShoot(usize),
    /// Motion tour: freeze the animations mid-way, then capture.
    TourShootNow(usize),
    TourShootFrozen(usize),
    TourSaved(usize, window::Screenshot),
    /// After resume from sleep: LEDs back to the saved state.
    RestoreOutput,
    /// Hides an information banner for good.
    DismissNotice(&'static str),
    // Motion
    /// A colour picker finished collapsing.
    PickerHidden(EffectKind, &'static str),
    /// A banner finished collapsing.
    BannerHidden(&'static str),
    // Updates (GitHub releases)
    CheckUpdates,
    /// Shortly after start-up, if enabled and not done recently.
    AutoCheckUpdates,
    UpdateChecked {
        manual: bool,
        result: Result<crate::update::Check, String>,
    },
    SetAutoUpdateCheck(bool),
    InstallUpdate,
    UpdateProgress(crate::update::Progress),
    /// Restart from the new AppImage / run the downloaded installer.
    ApplyUpdate,
    UpdateApplied(Result<(), String>),
    // Misc
    DismissSnackbar(u64),
    SaveConfig,
    /// The window is gone: hand the memory it used back to the system.
    TrimMemory,
}

/// The numbers of a message are numbers. A slider or a canvas squeezed to
/// nothing divides by zero; kept, such a value would be drawn nowhere and
/// saved as `null`.
pub(super) fn makes_sense(message: &Message) -> bool {
    match message {
        Message::SetBrightness(v)
        | Message::SetSaturation(v)
        | Message::ResizeSelected(v)
        | Message::SetRotation(v)
        | Message::SetDeviceBrightness(_, v)
        | Message::SetAnimationSpeed(v)
        | Message::SetGlassTransparency(v)
        | Message::LedGamma(v)
        | Message::WhiteChannel(_, v)
        | Message::DisplayInterval(_, v)
        | Message::DisplayCycle(_, v)
        | Message::DisplayBrightness(_, v)
        | Message::ControllerButton(_, v)
        | Message::SetParam(_, _, ParamValue::Number(v))
        | Message::SetOwnParam(.., ParamValue::Number(v)) => v.is_finite(),
        #[cfg(target_os = "linux")]
        Message::SetScreenIdleMinutes(v) => v.is_finite(),
        Message::CanvasMove(_, p) => [p.x, p.y, p.w, p.h, p.rotation]
            .iter()
            .all(|v| v.is_finite()),
        _ => true,
    }
}
