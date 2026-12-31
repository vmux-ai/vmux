use std::ops::Deref;
use std::str::FromStr;

#[vmux_api::contract(Copy, Default, Eq, Hash)]
pub struct RgbColor(pub [u8; 3]);

impl From<RgbColor> for [u8; 3] {
    fn from(color: RgbColor) -> Self {
        color.0
    }
}

impl From<[u8; 3]> for RgbColor {
    fn from(value: [u8; 3]) -> Self {
        Self(value)
    }
}

#[vmux_api::contract(Copy, Eq, Hash)]
pub struct AnsiPalette([RgbColor; 16]);

impl Deref for AnsiPalette {
    type Target = [RgbColor; 16];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<[[u8; 3]; 16]> for AnsiPalette {
    fn from(value: [[u8; 3]; 16]) -> Self {
        Self(value.map(RgbColor::from))
    }
}

#[vmux_api::contract(Copy, Default, Eq, Hash)]
#[serde(rename_all = "lowercase")]
pub enum CursorStyle {
    #[default]
    Block,
    Bar,
    Underline,
}

impl From<CursorStyle> for &'static str {
    fn from(value: CursorStyle) -> Self {
        match value {
            CursorStyle::Block => "block",
            CursorStyle::Bar => "bar",
            CursorStyle::Underline => "underline",
        }
    }
}

impl AsRef<str> for CursorStyle {
    fn as_ref(&self) -> &str {
        <&'static str>::from(*self)
    }
}

impl FromStr for CursorStyle {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        match value {
            "block" => Ok(Self::Block),
            "bar" | "beam" => Ok(Self::Bar),
            "underline" => Ok(Self::Underline),
            _ => Err(format!("unknown terminal cursor style: {value}")),
        }
    }
}

#[vmux_api::contract(Default)]
pub enum TermColor {
    #[default]
    Default,
    Indexed(u8),
    Rgb(u8, u8, u8),
}

#[vmux_api::contract(Copy, Eq)]
pub struct TermSelectionRange {
    pub start_col: u16,
    pub start_row: u16,
    pub end_col: u16,
    pub end_row: u16,
    pub is_block: bool,
}

#[vmux_api::contract(Default)]
pub struct TermLine {
    pub spans: Vec<TermSpan>,
    #[serde(default)]
    pub links: Vec<LinkRange>,
}

#[vmux_api::contract(Default)]
pub struct LinkRange {
    pub start_col: u16,
    pub end_col: u16,
    pub url: String,
}

#[vmux_api::contract(Default)]
pub struct TermSpan {
    pub text: String,
    pub fg: TermColor,
    pub bg: TermColor,
    pub flags: u16,
    #[serde(default)]
    pub col: u16,
    #[serde(default)]
    pub grid_cols: u16,
    #[serde(default)]
    pub underline_color: Option<TermColor>,
}

pub const FLAG_BOLD: u16 = 1;
pub const FLAG_ITALIC: u16 = 2;
pub const FLAG_UNDERLINE: u16 = 4;
pub const FLAG_STRIKETHROUGH: u16 = 8;
pub const FLAG_DIM: u16 = 16;
pub const FLAG_INVERSE: u16 = 32;
pub const FLAG_BLINK: u16 = 64;
pub const FLAG_HIDDEN: u16 = 128;
pub const FLAG_UNDERCURL: u16 = 256;
pub const FLAG_DOUBLE_UNDERLINE: u16 = 512;
pub const FLAG_DOTTED_UNDERLINE: u16 = 1024;
pub const FLAG_DASHED_UNDERLINE: u16 = 2048;

#[vmux_api::contract]
pub struct TermCursor {
    pub col: u16,
    pub row: u32,
    pub shape: CursorShape,
    pub visible: bool,
    #[serde(default)]
    pub ch: String,
}

impl Default for TermCursor {
    fn default() -> Self {
        Self {
            col: 0,
            row: 0,
            shape: CursorShape::Block,
            visible: true,
            ch: " ".into(),
        }
    }
}

#[vmux_api::contract(Copy, Eq)]
pub enum CursorShape {
    Block,
    Beam,
    Underline,
}

pub const MOD_CTRL: u8 = 1;
pub const MOD_ALT: u8 = 2;
pub const MOD_SHIFT: u8 = 4;
pub const MOD_SUPER: u8 = 8;

#[vmux_api::contract]
pub struct TermViewportPatch {
    pub changed_lines: Vec<(u32, TermLine)>,
    pub cursor: TermCursor,
    pub cols: u16,
    pub rows: u16,
    pub selection: Option<TermSelectionRange>,
    #[serde(default)]
    pub copy_mode: bool,
    pub full: bool,
    #[serde(default)]
    pub first_row: u32,
    #[serde(default)]
    pub total_rows: u32,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub mouse: bool,
    #[serde(default)]
    pub evicted_total: u64,
}
