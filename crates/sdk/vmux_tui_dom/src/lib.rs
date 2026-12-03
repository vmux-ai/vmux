pub use driver::dom::{TuiDom, TuiEffect, TuiPageComponent, TuiPageHost};
pub use driver::terminal::{InputParser, TerminalDriver, TerminalError, TerminalOptions};
pub use elements::{NodeKind, NodeSpec, ScrollWheelEvent, TextChangeEvent};
pub use encoder::encode_frame_diff;
pub use grid::{Cell, CellGrid, CellRect, HitRegion, TuiHitMap, grapheme_cells, measure_text};
pub use input::{
    TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiMouseButton, TuiMouseEvent, TuiMouseKind,
    TuiTerminalInput,
};
pub use plugin::TuiPlugin;
pub use render::{TuiNode, TuiRenderPlugin, TuiRenderSet};
pub use runner::TuiRunner;
pub use style::{
    BorderStyle, CellModifiers, CellStyle, Color, ColorProfile, EdgeInsets, Overflow, TextWrap,
    TuiStyle,
};
pub use surface::{TuiDomStore, TuiPage, TuiPageRegistration, TuiSurfacePlugin};
pub use terminal_plugin::{
    TuiAnimationActive, TuiConfig, TuiExitSet, TuiInputSet, TuiSession, TuiTerminalPlugin,
    TuiViewport,
};

pub mod components;
pub mod driver;
pub mod elements;
pub mod encoder;
pub mod grid;
pub mod input;
pub mod parser;
pub mod plugin;
pub mod render;
pub mod runner;
pub mod style;
pub mod surface;
pub mod terminal_plugin;

pub mod prelude {
    pub use crate::components::{
        Badge, KeyHint, MatrixRain, Modal, Popover, Rule, ScrollView, Text, TextInput, View,
        VirtualList,
    };
    pub use crate::elements::{ScrollWheelEvent, TextChangeEvent};
    pub use crate::input::{
        TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiMouseButton, TuiMouseEvent, TuiMouseKind,
        TuiTerminalInput,
    };
    pub use crate::plugin::TuiPlugin;
    pub use crate::runner::TuiRunner;
    pub use crate::style::{
        BorderStyle, CellModifiers, CellStyle, Color, ColorProfile, EdgeInsets, Overflow, TextWrap,
        TuiStyle,
    };
    pub use crate::surface::{TuiPage, TuiPageRegistration};
    pub use vmux_flex::{AlignItems, Display, FlexDirection, JustifyContent, PositionType, Val};
}
