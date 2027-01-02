use vmux_simulator::{HardwareButton, KeyModifiers, Snapshot, TouchPhase};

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

impl From<&Snapshot> for SimulatorUiState {
    fn from(snapshot: &Snapshot) -> Self {
        Self {
            port: snapshot.port,
            status: snapshot.status.clone(),
            error: snapshot.error.clone(),
            capability: snapshot.capability.clone(),
            version: snapshot.version.clone(),
            device_name: snapshot.device_name.clone(),
            frame_width: snapshot.frame_width,
            frame_height: snapshot.frame_height,
            frame_stride: snapshot.frame_stride,
            recording: snapshot.recording,
            last_recording_path: snapshot.last_recording_path.clone(),
            baseline_path: snapshot.baseline_path.clone(),
            diff_ratio_bps: snapshot.diff_ratio_bps,
            diff_image_path: snapshot.diff_image_path.clone(),
            diff_status: snapshot.diff_status.clone(),
            logs_open: snapshot.logs_open,
            logs_filter: snapshot.logs_filter.clone(),
            console_logs: snapshot.console_logs.clone(),
        }
    }
}

impl From<&SimulatorUiState> for Snapshot {
    fn from(state: &SimulatorUiState) -> Self {
        Self {
            port: state.port,
            status: state.status.clone(),
            error: state.error.clone(),
            capability: state.capability.clone(),
            version: state.version.clone(),
            device_name: state.device_name.clone(),
            frame_width: state.frame_width,
            frame_height: state.frame_height,
            frame_stride: state.frame_stride,
            recording: state.recording,
            last_recording_path: state.last_recording_path.clone(),
            baseline_path: state.baseline_path.clone(),
            diff_ratio_bps: state.diff_ratio_bps,
            diff_image_path: state.diff_image_path.clone(),
            diff_status: state.diff_status.clone(),
            logs_open: state.logs_open,
            logs_filter: state.logs_filter.clone(),
            console_logs: state.console_logs.clone(),
        }
    }
}

#[vmux_api::ui_event(Default)]
pub struct SimulatorTouch {
    pub phase: TouchPhase,
    pub x: f32,
    pub y: f32,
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
    pub modifiers: KeyModifiers,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct SimulatorInputHardwareButtonRequest {
    pub button: HardwareButton,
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
