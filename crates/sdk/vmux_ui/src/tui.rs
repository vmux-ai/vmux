#[cfg(feature = "tui")]
pub use dom::{Osc52Sequence, TuiDom, TuiEffect, TuiPageComponent, TuiPageHost};
#[cfg(feature = "tui")]
pub use elements::{NodeKind, NodeSpec, ScrollWheelEvent, TextChangeEvent};
#[cfg(feature = "tui")]
pub use encoder::{AnsiRenderPlugin, EncodedAnsiFrame, FrameDiffEncoder};
#[cfg(feature = "tui")]
pub use focus::{
    AutoFocus, FocusCause, FocusClear, FocusDirection, FocusGained, FocusLost, FocusNavigate,
    FocusRequest, FocusRing, TabGroup, TabIndex, TuiFocusPlugin,
};
#[cfg(feature = "tui")]
pub use grid::{Cell, CellGrid, CellRect, GridLayout, HitRegion, HitTest, TextCells, TuiHitMap};
#[cfg(feature = "tui")]
pub use input::{
    TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiMouseButton, TuiMouseEvent, TuiMouseKind,
    TuiTerminalInput,
};
#[cfg(feature = "tui")]
pub use plugin::{TuiDomPlugin, TuiPlugin};
#[cfg(feature = "tui")]
pub use render::{TuiNode, TuiRenderPlugin, TuiRenderSet, VirtualDomGridPlugin};
#[cfg(feature = "tui")]
pub use runner::{TuiRunOutcome, TuiRunner};
#[cfg(feature = "tui")]
pub use style::{
    BorderStyle, CellModifiers, CellStyle, Color, ColorProfile, EdgeInsets, KittyKeyboardSupport,
    Overflow, TerminalEnv, TextWrap, TuiStyle, TuiStyleLayout,
};
#[cfg(feature = "tui")]
pub use surface::{
    TuiDomStore, TuiPage, TuiPageMount, TuiPageRegistration, TuiPageRegistrationMount,
    TuiSurfacePlugin,
};
#[cfg(feature = "tui")]
pub use svg::CellGridSvg;
#[cfg(feature = "tui")]
pub use terminal::{InputParser, TerminalDriver, TerminalError, TerminalOptions};
#[cfg(feature = "tui")]
pub use terminal_plugin::{
    TerminalSurfacePlugin, TuiAnimationActive, TuiConfig, TuiExitSet, TuiInputSet, TuiSession,
    TuiTerminalPlugin, TuiViewport,
};
#[cfg(feature = "tui-theme")]
pub use theme::{
    AnsiBold, AnsiFgBg, AnsiFgBgBold, AnsiMuted, AnsiPrimary, AnsiText, BarPosition, DisplayWidth,
    FittedTitle, HeaderRow, Palette, Rgb, ShortTitle, SidebarEdge, SpaceHeaderRow, SurfaceRow,
    Theme, ThemeList, ThemePreset, TruncatedText,
};
#[cfg(feature = "tui")]
pub use theme::{TuiPalette, TuiThemeRef, use_tui_palette};

#[cfg(feature = "tui")]
pub mod components;
#[cfg(feature = "tui")]
pub mod dom;
#[cfg(feature = "tui")]
pub mod elements;
#[cfg(feature = "tui")]
pub mod encoder;
#[cfg(feature = "tui")]
pub mod focus;
#[cfg(feature = "tui")]
pub mod grid;
#[cfg(feature = "tui")]
pub mod input;
#[cfg(feature = "tui")]
pub mod parser;
#[cfg(feature = "tui")]
pub mod plugin;
#[cfg(feature = "tui")]
pub mod primitives;
#[cfg(feature = "tui")]
pub mod render;
#[cfg(feature = "tui")]
pub mod runner;
#[cfg(feature = "tui")]
pub mod style;
#[cfg(feature = "tui")]
pub mod surface;
#[cfg(feature = "tui")]
pub mod surface_bridge;
#[cfg(feature = "tui")]
pub mod svg;
#[cfg(feature = "tui")]
pub mod terminal;
#[cfg(feature = "tui")]
pub mod terminal_plugin;
#[cfg(feature = "tui-theme")]
pub mod theme;

#[cfg(feature = "tui")]
pub mod prelude {
    pub use super::components::{
        Badge, KeyHint, MatrixRain, Modal, Popover, Rule, ScrollView, Text, TextInput, View,
        VirtualList,
    };
    pub use super::elements::{ScrollWheelEvent, TextChangeEvent};
    pub use super::focus::{
        AutoFocus, FocusCause, FocusClear, FocusDirection, FocusGained, FocusLost, FocusNavigate,
        FocusRequest, FocusRing, TabGroup, TabIndex, TuiFocusPlugin,
    };
    pub use super::input::{
        TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiMouseButton, TuiMouseEvent, TuiMouseKind,
        TuiTerminalInput,
    };
    pub use super::plugin::{TuiDomPlugin, TuiPlugin};
    pub use super::primitives::{
        TuiAccordion, TuiAccordionSection, TuiProgress, TuiRadioGroup, TuiRadioOption,
        TuiSeparator, TuiTabItem, TuiTabs, TuiToastItem, TuiToastStack,
    };
    pub use super::runner::{TuiRunOutcome, TuiRunner};
    pub use super::style::{
        BorderStyle, CellModifiers, CellStyle, Color, ColorProfile, EdgeInsets, Overflow, TextWrap,
        TuiStyle,
    };
    pub use super::surface::{
        TuiPage, TuiPageMount, TuiPageRegistration, TuiPageRegistrationMount,
    };
    pub use super::theme::{TuiPalette, TuiThemeRef, use_tui_palette};
    pub use vmux_flex::{AlignItems, Direction, Display, JustifyContent, PositionType, Val};
}
