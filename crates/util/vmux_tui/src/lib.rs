pub use theme::{BarPosition, Palette, Rgb, Theme, ThemePreset, ThemeStore};

#[cfg(feature = "runtime")]
pub use cli::TuiPlugin;
#[cfg(feature = "framework")]
pub use framework::{
    TuiFrame, TuiFrameSet, TuiFrameworkPlugin, TuiHostConfig, TuiKeyCode, TuiKeyEvent,
    TuiMouseEvent, TuiRect, TuiResizeEvent, TuiScreen,
};

#[cfg(feature = "framework")]
pub mod prelude {
    pub use crate::framework::{
        TuiFrame, TuiFrameSet, TuiFrameworkPlugin, TuiHostConfig, TuiKeyCode, TuiKeyEvent,
        TuiMouseEvent, TuiRect, TuiResizeEvent, TuiScreen,
    };
    pub use crate::theme::{BarPosition, Palette, Rgb, Theme, ThemePreset, ThemeStore};
}

#[cfg(feature = "runtime")]
mod cli;
mod driver;
#[cfg(feature = "framework")]
mod framework;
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
#[cfg(feature = "runtime")]
mod world;
