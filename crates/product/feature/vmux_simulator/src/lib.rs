#[cfg(feature = "host")]
pub use host::{
    Axe, HardwareButtonRequest, SimulatorButtonPressRequest, SimulatorClipboardRequest,
    SimulatorControlResponse, SimulatorDevice, SimulatorFocusSet, SimulatorInputSet,
    SimulatorKeyPressRequest, SimulatorScreenshot, SimulatorScreenshotRequest,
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

#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
pub mod ui;

#[cfg(feature = "host")]
mod host;
#[cfg(feature = "host")]
mod platform;
