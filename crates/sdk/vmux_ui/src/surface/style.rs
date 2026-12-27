#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Axis {
    Horizontal,
    #[default]
    Vertical,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum SurfaceSize {
    #[default]
    Auto,
    Cells(u16),
    Px(f32),
    Percent(f32),
    Fill,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct SurfaceInsets {
    pub left: u16,
    pub right: u16,
    pub top: u16,
    pub bottom: u16,
}

impl From<u16> for SurfaceInsets {
    fn from(value: u16) -> Self {
        Self {
            left: value,
            right: value,
            top: value,
            bottom: value,
        }
    }
}

impl From<(u16, u16)> for SurfaceInsets {
    fn from((x, y): (u16, u16)) -> Self {
        Self {
            left: x,
            right: x,
            top: y,
            bottom: y,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SurfaceAlign {
    Start,
    Center,
    End,
    #[default]
    Stretch,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SurfaceJustify {
    #[default]
    Start,
    Center,
    End,
    SpaceBetween,
    SpaceAround,
    SpaceEvenly,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SurfaceBorder {
    #[default]
    None,
    Single,
    Rounded,
    Double,
    Heavy,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SurfaceRole {
    #[default]
    Transparent,
    Canvas,
    Surface,
    Elevated,
    Header,
    Modal,
    Badge,
    Input,
    Button,
    Divider,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SemanticTone {
    #[default]
    Default,
    Muted,
    Primary,
    Accent,
    Success,
    Warning,
    Destructive,
    Info,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SurfaceOverflow {
    #[default]
    Visible,
    Clip,
    Scroll,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum SurfaceWrap {
    #[default]
    Truncate,
    Wrap,
    None,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SurfaceStyle {
    pub axis: Axis,
    pub width: SurfaceSize,
    pub height: SurfaceSize,
    pub min_width: SurfaceSize,
    pub min_height: SurfaceSize,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub padding: SurfaceInsets,
    pub gap: u16,
    pub align: SurfaceAlign,
    pub justify: SurfaceJustify,
    pub border: SurfaceBorder,
    pub border_tone: Option<SemanticTone>,
    pub role: SurfaceRole,
    pub tone: SemanticTone,
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub reverse: bool,
    pub overflow: SurfaceOverflow,
    pub wrap: SurfaceWrap,
    pub z_index: i32,
    pub hidden: bool,
}

impl Default for SurfaceStyle {
    fn default() -> Self {
        Self {
            axis: Axis::Vertical,
            width: SurfaceSize::Auto,
            height: SurfaceSize::Auto,
            min_width: SurfaceSize::Auto,
            min_height: SurfaceSize::Auto,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            padding: SurfaceInsets::default(),
            gap: 0,
            align: SurfaceAlign::Stretch,
            justify: SurfaceJustify::Start,
            border: SurfaceBorder::None,
            border_tone: None,
            role: SurfaceRole::Transparent,
            tone: SemanticTone::Default,
            bold: false,
            dim: false,
            italic: false,
            underline: false,
            strikethrough: false,
            reverse: false,
            overflow: SurfaceOverflow::Visible,
            wrap: SurfaceWrap::Truncate,
            z_index: 0,
            hidden: false,
        }
    }
}
