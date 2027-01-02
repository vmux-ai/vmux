pub use storage::theme::ThemeStore;
pub use vmux_ui::tui::theme::{
    AnsiBold, AnsiFgBg, AnsiFgBgBold, AnsiMuted, AnsiPrimary, AnsiText, BarPosition, DisplayWidth,
    FittedTitle, HeaderRow, Palette, Rgb, ShortTitle, SidebarEdge, SpaceHeaderRow, SurfaceRow,
    Theme, ThemeList, ThemePreset, TruncatedText,
};

#[cfg(feature = "runtime")]
pub use cli::TuiPlugin;
#[cfg(feature = "framework")]
pub use frame::{TuiBarDraw, TuiBoxDraw, TuiFrameSnapshot};
#[cfg(feature = "framework")]
pub use framework::{
    TuiFrame, TuiFrameSet, TuiHostConfig, TuiHostPlugin, TuiKeyCode, TuiKeyEvent, TuiMouseEvent,
    TuiRect, TuiResizeEvent, TuiScreen,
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

pub(crate) mod theme {
    #[cfg(feature = "framework")]
    pub use crate::storage::theme::ThemeStore;
    #[cfg(any(feature = "framework", feature = "runtime", test))]
    pub use vmux_ui::tui::theme::DisplayWidth;
    #[cfg(any(feature = "runtime", test))]
    pub use vmux_ui::tui::theme::Palette;
    pub use vmux_ui::tui::theme::Rgb;
    #[cfg(feature = "runtime")]
    pub use vmux_ui::tui::theme::{
        AnsiBold, AnsiMuted, AnsiPrimary, AnsiText, BarPosition, FittedTitle, ShortTitle,
        SidebarEdge, SpaceHeaderRow, SurfaceRow, ThemeList,
    };
    #[cfg(feature = "framework")]
    pub use vmux_ui::tui::theme::{AnsiFgBg, AnsiFgBgBold, HeaderRow, TruncatedText};
    #[cfg(any(feature = "framework", test))]
    pub use vmux_ui::tui::theme::{Theme, ThemePreset};
}

#[cfg(feature = "framework")]
pub mod prelude {
    pub use crate::frame::{TuiBarDraw, TuiBoxDraw, TuiFrameSnapshot};
    pub use crate::framework::{
        TuiFrame, TuiFrameSet, TuiHostConfig, TuiHostPlugin, TuiKeyCode, TuiKeyEvent,
        TuiMouseEvent, TuiRect, TuiResizeEvent, TuiScreen,
    };
    pub use crate::grid::{TuiCell, TuiGrid};
    pub use crate::storage::theme::ThemeStore;
    pub use crate::tty_session::{
        BoxDrawingMode, DegradedFrame, TerminalColorProfile, TtyEnvironment, TtySessionMode,
        TtySessionPlugin, TtySessionProfile,
    };
    pub use vmux_ui::tui::theme::{BarPosition, Palette, Rgb, Theme, ThemePreset};
}

#[cfg(feature = "runtime")]
pub mod git_tui;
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
mod platform;
#[cfg(feature = "runtime")]
mod render;
#[cfg(feature = "runtime")]
mod service;
#[cfg(feature = "runtime")]
mod session;
#[cfg(feature = "runtime")]
mod settings;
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
