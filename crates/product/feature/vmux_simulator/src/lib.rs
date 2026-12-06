#[cfg(host)]
pub use host::{
    Axe, HardwareButtonRequest, SimulatorButtonPressRequest, SimulatorClipboardRequest,
    SimulatorControlResponse, SimulatorDevice, SimulatorFocusSet, SimulatorInputSet,
    SimulatorKeyPressRequest, SimulatorScreenshot, SimulatorScreenshotRequest,
    SimulatorScreenshotResponse, SimulatorSoftwareKeyboardRequest, SimulatorSwipeRequest,
    SimulatorTapRequest, SimulatorToolPlugin, SimulatorTypeTextRequest,
};

#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;

pub mod event;
pub mod url;

#[vmux_page::page]
pub struct SimulatorPlugin;

#[cfg(ui)]
pub mod ui;

#[cfg(host)]
mod driver;
#[cfg(host)]
mod host;
