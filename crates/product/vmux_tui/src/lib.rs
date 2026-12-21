pub(crate) use vmux_tui_dom::theme;
pub use vmux_tui_dom::theme::{BarPosition, Palette, Rgb, Theme, ThemePreset, ThemeStore};

#[cfg(feature = "runtime")]
pub use cli::TuiPlugin;
#[cfg(feature = "runtime")]
pub use driver::window_host::{TuiWindowHost, TuiWindowHostMut};
#[cfg(feature = "framework")]
pub use framework::{
    TuiFrame, TuiFrameMut, TuiFrameOps, TuiFrameSet, TuiHostConfig, TuiHostPlugin, TuiKeyCode,
    TuiKeyEvent, TuiKeyOps, TuiMouseEvent, TuiMouseOps, TuiRect, TuiResizeEvent, TuiScreen,
    TuiScreenMut, TuiScreenOps,
};
pub use grid::{TuiCell, TuiGrid};
#[cfg(feature = "runtime")]
pub use vmux_api::protocol::AgentTuiWindowOpen;
#[cfg(feature = "window")]
pub use window::{OpenTuiWindowRequest, TuiWindowPlugin};

#[cfg(feature = "framework")]
pub mod prelude {
    pub use crate::framework::{
        TuiFrame, TuiFrameMut, TuiFrameOps, TuiFrameSet, TuiHostConfig, TuiHostPlugin, TuiKeyCode,
        TuiKeyEvent, TuiKeyOps, TuiMouseEvent, TuiMouseOps, TuiRect, TuiResizeEvent, TuiScreen,
        TuiScreenMut, TuiScreenOps,
    };
    pub use crate::grid::{TuiCell, TuiGrid};
    pub use vmux_tui_dom::theme::{BarPosition, Palette, Rgb, Theme, ThemePreset, ThemeStore};
}

#[cfg(feature = "runtime")]
pub mod start_tui;
#[cfg(feature = "runtime")]
pub mod workspace_tui;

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
mod platform;
#[cfg(feature = "runtime")]
mod render;
#[cfg(feature = "runtime")]
mod service;
#[cfg(feature = "runtime")]
mod session;
#[cfg(feature = "runtime")]
mod settings;
#[cfg(feature = "window")]
mod window;
#[cfg(feature = "runtime")]
mod world;
