#[cfg(feature = "dom")]
pub use dom::{Osc52Sequence, TuiDom, TuiDomMut, TuiEffect, TuiPageComponent, TuiPageHost};
#[cfg(feature = "dom")]
pub use elements::{NodeKind, NodeSpec, ScrollWheelEvent, TextChangeEvent};
#[cfg(feature = "dom")]
pub use encoder::{AnsiRenderPlugin, EncodedAnsiFrame, FrameDiffEncoder};
#[cfg(feature = "dom")]
pub use focus::{
    AutoFocus, FocusCause, FocusClear, FocusDirection, FocusGained, FocusLost, FocusNavigate,
    FocusRequest, FocusRing, TabGroup, TabIndex, TuiFocusPlugin,
};
#[cfg(feature = "dom")]
pub use grid::{Cell, CellGrid, CellRect, GridLayout, HitRegion, HitTest, TextCells, TuiHitMap};
#[cfg(feature = "dom")]
pub use input::{
    TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiMouseButton, TuiMouseEvent, TuiMouseKind,
    TuiTerminalInput,
};
#[cfg(feature = "dom")]
pub use plugin::{TuiDomPlugin, TuiPlugin};
#[cfg(feature = "dom")]
pub use render::{TuiNode, TuiRenderPlugin, TuiRenderSet, VirtualDomGridPlugin};
#[cfg(feature = "dom")]
pub use runner::TuiRunner;
#[cfg(feature = "dom")]
pub use style::{
    BorderStyle, CellModifiers, CellStyle, Color, ColorProfile, EdgeInsets, KittyKeyboardSupport,
    Overflow, TerminalEnv, TextWrap, TuiStyle, TuiStyleLayout,
};
#[cfg(feature = "dom")]
pub use surface::{TuiDomStore, TuiPage, TuiPageRegistration, TuiSurfacePlugin};
#[cfg(feature = "dom")]
pub use svg::CellGridSvg;
#[cfg(feature = "dom")]
pub use terminal::{InputParser, TerminalDriver, TerminalError, TerminalOptions};
#[cfg(feature = "dom")]
pub use terminal_plugin::{
    TerminalSurfacePlugin, TuiAnimationActive, TuiConfig, TuiExitSet, TuiInputSet, TuiSession,
    TuiTerminalPlugin, TuiViewport,
};
#[cfg(feature = "theme")]
pub use theme::{BarPosition, Palette, Rgb, Theme, ThemePreset};
#[cfg(all(feature = "dom", feature = "theme"))]
pub use theme::{TuiPalette, TuiThemeRef, use_tui_palette};

#[cfg(feature = "dom")]
pub mod components;
#[cfg(feature = "dom")]
pub mod dom;
#[cfg(feature = "dom")]
pub mod elements;
#[cfg(feature = "dom")]
pub mod encoder;
#[cfg(feature = "dom")]
pub mod focus;
#[cfg(feature = "dom")]
pub mod grid;
#[cfg(feature = "dom")]
pub mod input;
#[cfg(feature = "dom")]
pub mod parser;
#[cfg(feature = "dom")]
mod platform;
#[cfg(feature = "dom")]
pub mod plugin;
#[cfg(feature = "dom")]
pub mod primitives;
#[cfg(feature = "dom")]
pub mod render;
#[cfg(feature = "dom")]
pub mod runner;
#[cfg(feature = "dom")]
pub mod style;
#[cfg(feature = "dom")]
pub mod surface;
#[cfg(feature = "dom")]
pub mod surface_bridge;
#[cfg(feature = "dom")]
pub mod svg;
#[cfg(feature = "dom")]
pub mod terminal;
#[cfg(feature = "dom")]
pub mod terminal_plugin;
#[cfg(feature = "theme")]
pub mod theme;

#[cfg(feature = "dom")]
pub mod prelude {
    pub use crate::components::{
        Badge, KeyHint, MatrixRain, Modal, Popover, Rule, ScrollView, Text, TextInput, View,
        VirtualList,
    };
    pub use crate::elements::{ScrollWheelEvent, TextChangeEvent};
    pub use crate::focus::{
        AutoFocus, FocusCause, FocusClear, FocusDirection, FocusGained, FocusLost, FocusNavigate,
        FocusRequest, FocusRing, TabGroup, TabIndex, TuiFocusPlugin,
    };
    pub use crate::input::{
        TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiMouseButton, TuiMouseEvent, TuiMouseKind,
        TuiTerminalInput,
    };
    pub use crate::plugin::{TuiDomPlugin, TuiPlugin};
    pub use crate::primitives::{
        TuiAccordion, TuiAccordionSection, TuiProgress, TuiRadioGroup, TuiRadioOption,
        TuiSeparator, TuiTabItem, TuiTabs, TuiToastItem, TuiToastStack,
    };
    pub use crate::runner::TuiRunner;
    pub use crate::style::{
        BorderStyle, CellModifiers, CellStyle, Color, ColorProfile, EdgeInsets, Overflow, TextWrap,
        TuiStyle,
    };
    pub use crate::surface::{TuiPage, TuiPageRegistration};
    #[cfg(feature = "theme")]
    pub use crate::theme::{TuiPalette, TuiThemeRef, use_tui_palette};
    pub use vmux_flex::{AlignItems, Display, FlexDirection, JustifyContent, PositionType, Val};
}
