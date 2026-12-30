#[cfg(feature = "host")]
pub use host::{
    Axe, CoreSimulatorKeyboardHelper, HardwareButtonRequest, SimulatorButtonPressRequest,
    SimulatorClipboardRequest, SimulatorControlResponse, SimulatorDevice, SimulatorFocusSet,
    SimulatorInputSet, SimulatorKeyPressRequest, SimulatorScreenshot, SimulatorScreenshotRequest,
    SimulatorScreenshotResponse, SimulatorSwipeRequest, SimulatorTapRequest, SimulatorToolPlugin,
    SimulatorTypeTextRequest, SoftwareKeyboardRequest,
};

#[vmux_manifest::manifest]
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
