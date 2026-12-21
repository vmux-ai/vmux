#[cfg(all(feature = "host", not(target_os = "ios")))]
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

#[cfg(all(feature = "host", not(target_os = "ios")))]
#[vmux_page::page]
pub struct SimulatorPlugin;

#[cfg(all(feature = "ui", any(target_os = "ios", target_os = "macos")))]
pub mod ui;

#[cfg(all(feature = "host", not(target_os = "ios")))]
mod driver;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod host;
#[cfg(all(feature = "host", not(target_os = "ios")))]
mod platform;
