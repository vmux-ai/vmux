#[vmux_api::ui_state(Default)]
pub struct SimulatorUiState {
    pub port: u16,
    pub status: String,
    pub error: String,
    pub capability: String,
    pub version: String,
    pub device_name: String,
    pub frame_width: u32,
    pub frame_height: u32,
    pub frame_stride: u32,
    pub recording: bool,
    pub last_recording_path: String,
    pub baseline_path: String,
    pub diff_ratio_bps: Option<u32>,
    pub diff_image_path: String,
    pub diff_status: String,
    pub logs_open: bool,
    pub logs_filter: String,
    pub console_logs: Vec<String>,
}

#[vmux_api::ui_event(Default)]
pub struct SimulatorTouch {
    pub phase: SimulatorTouchPhase,
    pub x: f32,
    pub y: f32,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum SimulatorTouchPhase {
    #[default]
    Down,
    Move,
    Up,
    Cancel,
    Tap,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SimulatorInputTextRequest {
    pub text: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SimulatorInputKeyRequest {
    pub code: u16,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct SimulatorInputModifiedKeyRequest {
    pub code: u16,
    pub modifiers: SimulatorKeyModifiers,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct SimulatorInputHardwareButtonRequest {
    pub button: HardwareButton,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub struct SimulatorKeyModifiers {
    pub control: bool,
    pub shift: bool,
    pub alt: bool,
    pub meta: bool,
}

#[vmux_api::contract(Copy, Eq)]
pub enum HardwareButton {
    Home,
    Lock,
    Siri,
}

#[vmux_api::contract(Copy, Eq)]
pub enum SimulatorClipboardOperation {
    Copy,
    Cut,
    Paste,
    SelectAll,
}

#[vmux_api::ui_event]
pub struct SimulatorClipboardCopyRequest;

#[vmux_api::ui_event]
pub struct SimulatorClipboardCutRequest;

#[vmux_api::ui_event]
pub struct SimulatorClipboardPasteRequest;

#[vmux_api::ui_event]
pub struct SimulatorClipboardSelectAllRequest;

#[vmux_api::ui_event]
pub struct SimulatorSoftwareKeyboard;

#[vmux_api::ui_event]
pub struct SimulatorRecordToggleRequest;

#[vmux_api::ui_event]
pub struct SimulatorSaveBaselineRequest;

#[vmux_api::ui_event]
pub struct SimulatorVisualDiffRequest;

#[vmux_api::ui_event]
pub struct SimulatorToggleLogsRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct SimulatorLogsFilterRequest {
    pub query: String,
}

#[vmux_api::ui_event]
pub struct SimulatorLogsRefreshRequest;

#[vmux_api::ui_event]
pub struct SimulatorLogsClearRequest;

impl From<HardwareButton> for &'static str {
    fn from(button: HardwareButton) -> Self {
        match button {
            HardwareButton::Home => "home",
            HardwareButton::Lock => "lock",
            HardwareButton::Siri => "siri",
        }
    }
}

impl From<SimulatorKeyModifiers> for Vec<u8> {
    fn from(modifiers: SimulatorKeyModifiers) -> Self {
        let mut codes = Self::with_capacity(4);
        if modifiers.control {
            codes.push(224);
        }
        if modifiers.shift {
            codes.push(225);
        }
        if modifiers.alt {
            codes.push(226);
        }
        if modifiers.meta {
            codes.push(227);
        }
        codes
    }
}
