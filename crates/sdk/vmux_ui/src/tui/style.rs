use bevy_ecs::prelude::Component;
use vmux_flex::{AlignItems, Direction, Display, JustifyContent, Node, PositionType, UiRect, Val};

use crate::tui::theme::Rgb;

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub enum Color {
    #[default]
    Reset,
    Ansi(u8),
    Indexed(u8),
    Rgb(u8, u8, u8),
}

impl From<Rgb> for Color {
    fn from(rgb: Rgb) -> Self {
        Self::Rgb(rgb.0, rgb.1, rgb.2)
    }
}

impl From<(Color, ColorProfile)> for Color {
    fn from((color, profile): (Color, ColorProfile)) -> Self {
        match (color, profile) {
            (_, ColorProfile::Monochrome) => Self::Reset,
            (Self::Rgb(r, g, b), ColorProfile::Ansi256) => {
                if r == g && g == b {
                    let index = if r < 8 {
                        16
                    } else if r > 248 {
                        231
                    } else {
                        232 + (((u16::from(r) - 8) * 24) / 247) as u8
                    };
                    return Self::Indexed(index);
                }
                let ri = (u16::from(r) * 5 / 255) as u8;
                let gi = (u16::from(g) * 5 / 255) as u8;
                let bi = (u16::from(b) * 5 / 255) as u8;
                Self::Indexed(16 + 36 * ri + 6 * gi + bi)
            }
            (Self::Rgb(r, g, b), ColorProfile::Ansi16) => {
                let bright = u16::from(r) + u16::from(g) + u16::from(b) > 382;
                let code =
                    u8::from(r >= 128) | (u8::from(g >= 128) << 1) | (u8::from(b >= 128) << 2);
                Self::Ansi(if bright { code + 8 } else { code })
            }
            (Self::Indexed(index), ColorProfile::Ansi16) => {
                if index < 16 {
                    return Self::Ansi(index);
                }
                if index >= 232 {
                    let gray = index - 232;
                    return Self::Ansi(match gray {
                        0..=5 => 0,
                        6..=11 => 8,
                        12..=17 => 7,
                        _ => 15,
                    });
                }
                let offset = index - 16;
                let r = (offset / 36) * 51;
                let g = ((offset % 36) / 6) * 51;
                let b = (offset % 6) * 51;
                let bright = u16::from(r) + u16::from(g) + u16::from(b) > 382;
                let code =
                    u8::from(r >= 128) | (u8::from(g >= 128) << 1) | (u8::from(b >= 128) << 2);
                Self::Ansi(if bright { code + 8 } else { code })
            }
            (color, _) => color,
        }
    }
}

const KITTY_TERMS: [&str; 10] = [
    "kitty",
    "xterm-kitty",
    "wezterm",
    "ghostty",
    "xterm-ghostty",
    "foot",
    "foot-extra",
    "alacritty",
    "contour",
    "rio",
];

const KITTY_PROGRAMS: [&str; 9] = [
    "kitty",
    "ghostty",
    "wezterm",
    "iterm.app",
    "foot",
    "alacritty",
    "contour",
    "rio",
    "warp",
];

const TRUECOLOR_PROGRAMS: [&str; 11] = [
    "iterm.app",
    "wezterm",
    "ghostty",
    "kitty",
    "vscode",
    "hyper",
    "alacritty",
    "rio",
    "warp",
    "tabby",
    "contour",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TerminalEnv {
    pub colorterm: Option<String>,
    pub term: Option<String>,
    pub term_program: Option<String>,
    pub no_color: bool,
    pub tmux: bool,
    pub kitty_window_id: bool,
    pub wt_session: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KittyKeyboardSupport(pub bool);

impl From<&TerminalEnv> for KittyKeyboardSupport {
    fn from(env: &TerminalEnv) -> Self {
        let normalize = |value: Option<&str>| {
            value
                .map(|raw| raw.trim().to_ascii_lowercase())
                .filter(|trimmed| !trimmed.is_empty())
        };
        let term = normalize(env.term.as_deref());
        let program = normalize(env.term_program.as_deref());
        if matches!(program.as_deref(), Some("apple_terminal")) {
            return Self(false);
        }
        if term.as_deref().is_some_and(|value| {
            matches!(value, "dumb" | "linux" | "ansi" | "cons25")
                || value.starts_with("vt10")
                || value.starts_with("vt22")
                || value.starts_with("screen")
        }) {
            return Self(false);
        }
        if env.kitty_window_id {
            return Self(true);
        }
        Self(
            term.as_deref()
                .is_some_and(|value| KITTY_TERMS.contains(&value))
                || program
                    .as_deref()
                    .is_some_and(|value| KITTY_PROGRAMS.contains(&value)),
        )
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ColorProfile {
    #[default]
    TrueColor,
    Ansi256,
    Ansi16,
    Monochrome,
}

impl From<&TerminalEnv> for ColorProfile {
    fn from(env: &TerminalEnv) -> Self {
        if env.no_color {
            return Self::Monochrome;
        }
        let normalize = |value: Option<&str>| {
            value
                .map(|raw| raw.trim().to_ascii_lowercase())
                .filter(|trimmed| !trimmed.is_empty())
        };
        let term = normalize(env.term.as_deref());
        if term.as_deref() == Some("dumb") {
            return Self::Monochrome;
        }
        let colorterm = normalize(env.colorterm.as_deref());
        let program = normalize(env.term_program.as_deref());
        let is_apple_terminal = matches!(program.as_deref(), Some("apple_terminal"));
        let is_truecolor_colorterm = colorterm
            .as_deref()
            .is_some_and(|value| value.contains("truecolor") || value.contains("24bit"));
        let is_truecolor_term = term
            .as_deref()
            .is_some_and(|value| value.ends_with("-direct") || KITTY_TERMS.contains(&value));
        let is_truecolor_program = program
            .as_deref()
            .is_some_and(|value| TRUECOLOR_PROGRAMS.contains(&value));
        if !is_apple_terminal
            && (is_truecolor_colorterm
                || is_truecolor_term
                || is_truecolor_program
                || env.kitty_window_id
                || env.wt_session)
        {
            return Self::TrueColor;
        }
        if term
            .as_deref()
            .is_some_and(|value| value.contains("256color"))
        {
            return Self::Ansi256;
        }
        Self::Ansi16
    }
}

impl From<(Option<&str>, Option<&str>)> for ColorProfile {
    fn from((colorterm, term): (Option<&str>, Option<&str>)) -> Self {
        Self::from(&TerminalEnv {
            colorterm: colorterm.map(str::to_string),
            term: term.map(str::to_string),
            ..TerminalEnv::default()
        })
    }
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct CellModifiers {
    pub bold: bool,
    pub dim: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub reverse: bool,
}

#[derive(
    Clone,
    Copy,
    Debug,
    Default,
    PartialEq,
    Eq,
    Hash,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub struct CellStyle {
    pub fg: Color,
    pub bg: Color,
    pub modifiers: CellModifiers,
}

impl From<(CellStyle, CellStyle)> for CellStyle {
    fn from((style, parent): (CellStyle, CellStyle)) -> Self {
        Self {
            fg: if style.fg == Color::Reset {
                parent.fg
            } else {
                style.fg
            },
            bg: if style.bg == Color::Reset {
                parent.bg
            } else {
                style.bg
            },
            modifiers: CellModifiers {
                bold: style.modifiers.bold || parent.modifiers.bold,
                dim: style.modifiers.dim || parent.modifiers.dim,
                italic: style.modifiers.italic || parent.modifiers.italic,
                underline: style.modifiers.underline || parent.modifiers.underline,
                strikethrough: style.modifiers.strikethrough || parent.modifiers.strikethrough,
                reverse: style.modifiers.reverse || parent.modifiers.reverse,
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BorderStyle {
    #[default]
    None,
    Single,
    Rounded,
    Double,
    Heavy,
}

impl From<BorderStyle> for u16 {
    fn from(border: BorderStyle) -> Self {
        Self::from(!matches!(border, BorderStyle::None))
    }
}

impl From<BorderStyle>
    for Option<(
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
        &'static str,
    )>
{
    fn from(border: BorderStyle) -> Self {
        match border {
            BorderStyle::None => None,
            BorderStyle::Single => Some(("┌", "┐", "└", "┘", "─", "│")),
            BorderStyle::Rounded => Some(("╭", "╮", "╰", "╯", "─", "│")),
            BorderStyle::Double => Some(("╔", "╗", "╚", "╝", "═", "║")),
            BorderStyle::Heavy => Some(("┏", "┓", "┗", "┛", "━", "┃")),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Overflow {
    #[default]
    Visible,
    Clip,
    Scroll,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TextWrap {
    #[default]
    Truncate,
    Wrap,
    None,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EdgeInsets {
    pub left: u16,
    pub right: u16,
    pub top: u16,
    pub bottom: u16,
}

impl From<u16> for EdgeInsets {
    fn from(value: u16) -> Self {
        Self {
            left: value,
            right: value,
            top: value,
            bottom: value,
        }
    }
}

impl From<(u16, u16)> for EdgeInsets {
    fn from((x, y): (u16, u16)) -> Self {
        Self {
            left: x,
            right: x,
            top: y,
            bottom: y,
        }
    }
}

#[derive(Component, Clone, Debug, PartialEq)]
pub struct TuiStyle {
    pub display: Display,
    pub position: PositionType,
    pub direction: Direction,
    pub width: Val,
    pub height: Val,
    pub min_width: Val,
    pub min_height: Val,
    pub left: Val,
    pub right: Val,
    pub top: Val,
    pub bottom: Val,
    pub flex_grow: f32,
    pub flex_shrink: f32,
    pub flex_basis: Val,
    pub padding: EdgeInsets,
    pub row_gap: u16,
    pub column_gap: u16,
    pub align_items: AlignItems,
    pub justify_content: JustifyContent,
    pub border: BorderStyle,
    pub border_color: Color,
    pub cell: CellStyle,
    pub overflow: Overflow,
    pub wrap: TextWrap,
    pub z_index: i32,
}

impl Default for TuiStyle {
    fn default() -> Self {
        Self {
            display: Display::Flex,
            position: PositionType::Relative,
            direction: Direction::Column,
            width: Val::Auto,
            height: Val::Auto,
            min_width: Val::Auto,
            min_height: Val::Auto,
            left: Val::Auto,
            right: Val::Auto,
            top: Val::Auto,
            bottom: Val::Auto,
            flex_grow: 0.0,
            flex_shrink: 1.0,
            flex_basis: Val::Auto,
            padding: EdgeInsets::default(),
            row_gap: 0,
            column_gap: 0,
            align_items: AlignItems::Stretch,
            justify_content: JustifyContent::Default,
            border: BorderStyle::None,
            border_color: Color::Reset,
            cell: CellStyle::default(),
            overflow: Overflow::Visible,
            wrap: TextWrap::Truncate,
            z_index: 0,
        }
    }
}

#[derive(Clone, Copy)]
pub struct TuiStyleLayout<'a> {
    pub style: &'a TuiStyle,
    pub intrinsic_width: Option<u16>,
    pub intrinsic_height: Option<u16>,
}

impl From<TuiStyleLayout<'_>> for Node {
    fn from(layout: TuiStyleLayout<'_>) -> Self {
        let style = layout.style;
        let inset = u16::from(style.border);
        let width = match (style.width, layout.intrinsic_width) {
            (Val::Auto, Some(cells)) => Val::Px(f32::from(cells.saturating_add(inset * 2))),
            (value, _) => value,
        };
        let height = match (style.height, layout.intrinsic_height) {
            (Val::Auto, Some(cells)) => Val::Px(f32::from(cells.saturating_add(inset * 2))),
            (value, _) => value,
        };
        Self {
            display: style.display,
            position_type: style.position,
            left: style.left,
            right: style.right,
            top: style.top,
            bottom: style.bottom,
            width,
            height,
            min_width: style.min_width,
            min_height: style.min_height,
            padding: UiRect {
                left: Val::Px(f32::from(style.padding.left.saturating_add(inset))),
                right: Val::Px(f32::from(style.padding.right.saturating_add(inset))),
                top: Val::Px(f32::from(style.padding.top.saturating_add(inset))),
                bottom: Val::Px(f32::from(style.padding.bottom.saturating_add(inset))),
            },
            flex_direction: style.direction,
            flex_grow: style.flex_grow,
            flex_shrink: style.flex_shrink,
            flex_basis: style.flex_basis,
            row_gap: Val::Px(f32::from(style.row_gap)),
            column_gap: Val::Px(f32::from(style.column_gap)),
            align_items: style.align_items,
            justify_content: style.justify_content,
        }
    }
}
