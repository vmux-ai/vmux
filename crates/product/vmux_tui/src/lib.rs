pub(crate) use vmux_tui_dom::theme;
pub use vmux_tui_dom::theme::{BarPosition, Palette, Rgb, Theme, ThemePreset, ThemeStore};

#[cfg(feature = "runtime")]
pub use cli::TuiPlugin;
#[cfg(feature = "framework")]
pub use frame::{TuiFrameMut, TuiFrameSnapshot};
#[cfg(feature = "framework")]
pub use framework::{
    TuiFrame, TuiFrameSet, TuiHostConfig, TuiHostPlugin, TuiKeyCode, TuiKeyEvent, TuiKeyOps,
    TuiMouseEvent, TuiMouseOps, TuiRect, TuiResizeEvent, TuiScreen, TuiScreenOps,
};
pub use grid::{TuiCell, TuiGrid};
#[cfg(feature = "framework")]
pub use tty_session::{
    Ansi16Color, Ansi256Color, BoxDrawingMode, DegradedFrame, LoginSessionInvocation,
    LoginSessionSnippet, LoginSessionSpec, LoginSessionStatus, LoginSessionTarget,
    LoginSessionValidationError, TerminalColorProfile, TerminalEnterSequence, TerminalExitSequence,
    TtyEnvironment, TtySessionLaunchOptions, TtySessionMode, TtySessionPlugin, TtySessionProfile,
    TtySignalState, TtyTerminalModes, TtyTerminationSignal,
};
#[cfg(feature = "runtime")]
pub use vmux_api::protocol::AgentTuiWindowOpen;
#[cfg(feature = "window")]
pub use window::{OpenTuiWindowRequest, TuiWindowPlugin};
#[cfg(feature = "runtime")]
pub use window_host::{TuiWindowHost, TuiWindowHostMut};

#[cfg(feature = "framework")]
pub mod prelude {
    pub use crate::frame::{TuiFrameMut, TuiFrameSnapshot};
    pub use crate::framework::{
        TuiFrame, TuiFrameSet, TuiHostConfig, TuiHostPlugin, TuiKeyCode, TuiKeyEvent, TuiKeyOps,
        TuiMouseEvent, TuiMouseOps, TuiRect, TuiResizeEvent, TuiScreen, TuiScreenOps,
    };
    pub use crate::grid::{TuiCell, TuiGrid};
    pub use crate::tty_session::{
        BoxDrawingMode, DegradedFrame, TerminalColorProfile, TtyEnvironment, TtySessionMode,
        TtySessionPlugin, TtySessionProfile,
    };
    pub use vmux_tui_dom::theme::{BarPosition, Palette, Rgb, Theme, ThemePreset, ThemeStore};
}

#[cfg(feature = "runtime")]
pub mod start_tui;
#[cfg(feature = "runtime")]
pub mod workspace_tui;

#[cfg(feature = "runtime")]
mod cli;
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
mod page_host;
#[cfg(feature = "framework")]
mod platform;
#[cfg(feature = "runtime")]
mod render;
#[cfg(feature = "runtime")]
mod service;
#[cfg(feature = "runtime")]
mod session;
#[cfg(feature = "runtime")]
mod settings;
#[cfg(feature = "runtime")]
mod storage;
#[cfg(feature = "framework")]
mod terminal;
#[cfg(feature = "framework")]
mod tty_session;
#[cfg(feature = "window")]
mod window;
#[cfg(feature = "runtime")]
mod window_host;
#[cfg(feature = "runtime")]
mod world;
