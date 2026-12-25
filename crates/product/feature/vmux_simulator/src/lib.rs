#[cfg(feature = "host")]
pub use host::{
    Axe, CoreSimulatorKeyboardHelper, HardwareButtonRequest, SimulatorButtonPressRequest,
    SimulatorClipboardRequest, SimulatorControlResponse, SimulatorDevice, SimulatorFocusSet,
    SimulatorInputSet, SimulatorKeyPressRequest, SimulatorScreenshot, SimulatorScreenshotRequest,
    SimulatorScreenshotResponse, SimulatorSoftwareKeyboardRequest, SimulatorSwipeRequest,
    SimulatorTapRequest, SimulatorToolPlugin, SimulatorTypeTextRequest,
};

#[vmux_feature::manifest]
pub struct Feature;

pub mod event;
pub mod url;

#[cfg(feature = "host")]
#[vmux_page::page]
pub struct SimulatorPlugin;

#[cfg(feature = "ui")]
pub mod ui;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod storage;
