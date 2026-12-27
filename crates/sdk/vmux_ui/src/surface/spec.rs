use super::style::SurfaceStyle;

#[derive(Clone, Debug, PartialEq)]
pub enum SurfaceKind {
    Box,
    Text(String),
    Button {
        disabled: bool,
        active: bool,
    },
    Input {
        value: String,
        placeholder: String,
        caret: usize,
        multiline: bool,
        focused: bool,
        disabled: bool,
    },
    Scroll {
        scroll_x: u16,
        scroll_y: u16,
        scrollbar: bool,
    },
    Modal {
        backdrop: bool,
    },
    Divider {
        vertical: bool,
    },
    MatrixRain {
        tick: u64,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceNodeSpec {
    pub kind: SurfaceKind,
    pub id: Option<String>,
    pub focusable: bool,
    pub style: SurfaceStyle,
}
