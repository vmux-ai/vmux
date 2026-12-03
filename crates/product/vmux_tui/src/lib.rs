pub use theme::{BarPosition, Palette, Rgb, Theme, ThemePreset, ThemeStore};

#[cfg(feature = "runtime")]
pub use cli::TuiPlugin;
#[cfg(feature = "runtime")]
pub use driver::window_host::TuiWindowHost;
#[cfg(feature = "framework")]
pub use framework::{
    TuiFrame, TuiFrameSet, TuiFrameworkPlugin, TuiHostConfig, TuiKeyCode, TuiKeyEvent,
    TuiMouseEvent, TuiRect, TuiResizeEvent, TuiScreen,
};
pub use grid::{TuiCell, TuiGrid};
#[cfg(feature = "runtime")]
pub use vmux_api::protocol::AgentTuiWindowOpen;
#[cfg(feature = "window")]
pub use window::{OpenTuiWindowRequest, TuiWindowPlugin};

#[cfg(feature = "framework")]
pub mod prelude {
    pub use crate::framework::{
        TuiFrame, TuiFrameSet, TuiFrameworkPlugin, TuiHostConfig, TuiKeyCode, TuiKeyEvent,
        TuiMouseEvent, TuiRect, TuiResizeEvent, TuiScreen,
    };
    pub use crate::grid::{TuiCell, TuiGrid};
    pub use crate::theme::{BarPosition, Palette, Rgb, Theme, ThemePreset, ThemeStore};
}

#[cfg(feature = "runtime")]
pub mod start_tui;

#[cfg(feature = "runtime")]
mod cli;
mod driver;
#[cfg(feature = "framework")]
mod frame;
#[cfg(feature = "framework")]
mod framework;
mod grid;
#[cfg(feature = "framework")]
mod input;
#[cfg(feature = "runtime")]
mod navigator;
#[cfg(feature = "runtime")]
mod render;
#[cfg(feature = "runtime")]
mod service;
#[cfg(feature = "runtime")]
mod session;
#[cfg(feature = "runtime")]
mod settings;
mod theme;
#[cfg(feature = "window")]
mod window;
#[cfg(feature = "runtime")]
mod world;
