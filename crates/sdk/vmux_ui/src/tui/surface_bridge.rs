use crate::surface::{
    Axis, SemanticTone, SurfaceAlign, SurfaceBorder, SurfaceInsets, SurfaceJustify, SurfaceKeyCode,
    SurfaceKeyEvent, SurfaceKeyModifiers, SurfaceKind, SurfaceNodeSpec, SurfaceOverflow,
    SurfacePointerButton, SurfacePointerEvent, SurfacePointerKind, SurfaceRole, SurfaceSize,
    SurfaceTextChange, SurfaceWheelEvent, SurfaceWrap,
};
use vmux_flex::{AlignItems, Display, FlexDirection, JustifyContent, PositionType, Val};

use crate::tui::elements::{NodeKind, NodeSpec, ScrollWheelEvent, TextChangeEvent};
use crate::tui::input::{
    TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiMouseButton, TuiMouseEvent, TuiMouseKind,
};
use crate::tui::style::{
    BorderStyle, CellModifiers, CellStyle, Color, EdgeInsets, Overflow, TextWrap, TuiStyle,
};
use crate::tui::theme::Palette;

#[derive(Clone, Copy)]
pub struct SurfaceTranslation<'a> {
    pub spec: &'a SurfaceNodeSpec,
    pub palette: Palette,
}

impl From<(SemanticTone, Palette)> for Color {
    fn from((tone, palette): (SemanticTone, Palette)) -> Self {
        match tone {
            SemanticTone::Default => Self::from(palette.fg),
            SemanticTone::Muted => Self::from(palette.muted),
            SemanticTone::Primary => Self::from(palette.primary),
            SemanticTone::Accent => Self::from(palette.accent),
            SemanticTone::Success => Self::from(palette.green),
            SemanticTone::Warning => Self::from(palette.gold),
            SemanticTone::Destructive => Self::from(palette.red),
            SemanticTone::Info => Self::from(palette.cyan),
        }
    }
}

impl From<SurfaceTranslation<'_>> for TuiStyle {
    fn from(input: SurfaceTranslation<'_>) -> Self {
        let s = &input.spec.style;
        let p = input.palette;
        let tone_fg = Color::from((s.tone, p));
        let muted = Color::from(p.muted);
        let surface_bg = Color::from(p.surface);
        let (fg, bg, default_border) = match s.role {
            SurfaceRole::Transparent if matches!(s.tone, SemanticTone::Default) => {
                (Color::Reset, Color::Reset, muted)
            }
            SurfaceRole::Transparent => (tone_fg, Color::Reset, muted),
            SurfaceRole::Canvas => (tone_fg, Color::from(p.bg), muted),
            SurfaceRole::Surface
            | SurfaceRole::Elevated
            | SurfaceRole::Badge
            | SurfaceRole::Button => (tone_fg, surface_bg, muted),
            SurfaceRole::Header => (tone_fg, Color::from(p.header), muted),
            SurfaceRole::Modal => (Color::from(p.fg), surface_bg, Color::from(p.primary)),
            SurfaceRole::Input => (Color::from(p.fg), surface_bg, muted),
            SurfaceRole::Divider => (tone_fg, Color::Reset, tone_fg),
        };
        let border_color = s
            .border_tone
            .map_or(default_border, |t| Color::from((t, p)));
        let (row_gap, column_gap) = match s.axis {
            Axis::Vertical => (s.gap, 0),
            Axis::Horizontal => (0, s.gap),
        };
        let size_val = |size: SurfaceSize| match size {
            SurfaceSize::Auto => Val::Auto,
            SurfaceSize::Cells(cells) => Val::Px(f32::from(cells)),
            SurfaceSize::Px(px) if px.is_finite() => Val::Px((px / 8.0).max(1.0).round()),
            SurfaceSize::Px(_) => Val::Auto,
            SurfaceSize::Percent(pct) => Val::Percent(pct),
            SurfaceSize::Fill => Val::Percent(100.0),
        };
        Self {
            display: if s.hidden {
                Display::None
            } else {
                Display::Flex
            },
            direction: match s.axis {
                Axis::Horizontal => FlexDirection::Row,
                Axis::Vertical => FlexDirection::Column,
            },
            width: size_val(s.width),
            height: size_val(s.height),
            min_width: size_val(s.min_width),
            min_height: size_val(s.min_height),
            flex_grow: s.flex_grow,
            flex_shrink: s.flex_shrink,
            padding: EdgeInsets::from(s.padding),
            row_gap,
            column_gap,
            align_items: match s.align {
                SurfaceAlign::Stretch => AlignItems::Stretch,
                _ => AlignItems::Default,
            },
            justify_content: match s.justify {
                SurfaceJustify::SpaceBetween
                | SurfaceJustify::SpaceAround
                | SurfaceJustify::SpaceEvenly => JustifyContent::Stretch,
                _ => JustifyContent::Default,
            },
            border: match s.border {
                SurfaceBorder::None => BorderStyle::None,
                SurfaceBorder::Single => BorderStyle::Single,
                SurfaceBorder::Rounded => BorderStyle::Rounded,
                SurfaceBorder::Double => BorderStyle::Double,
                SurfaceBorder::Heavy => BorderStyle::Heavy,
            },
            border_color,
            cell: CellStyle {
                fg,
                bg,
                modifiers: CellModifiers {
                    bold: s.bold,
                    dim: s.dim,
                    italic: s.italic,
                    underline: s.underline,
                    strikethrough: s.strikethrough,
                    reverse: s.reverse,
                },
            },
            overflow: match s.overflow {
                SurfaceOverflow::Visible => Overflow::Visible,
                SurfaceOverflow::Clip => Overflow::Clip,
                SurfaceOverflow::Scroll => Overflow::Scroll,
            },
            wrap: match s.wrap {
                SurfaceWrap::Truncate => TextWrap::Truncate,
                SurfaceWrap::Wrap => TextWrap::Wrap,
                SurfaceWrap::None => TextWrap::None,
            },
            z_index: s.z_index,
            ..Self::default()
        }
    }
}

struct SurfaceKindStyle<'a>(SurfaceTranslation<'a>);

impl From<SurfaceKindStyle<'_>> for TuiStyle {
    fn from(SurfaceKindStyle(input): SurfaceKindStyle<'_>) -> Self {
        let mut style = Self::from(input);
        match &input.spec.kind {
            SurfaceKind::Button { disabled, active } => {
                if *disabled {
                    style.cell.fg = Color::from(input.palette.muted);
                    style.cell.modifiers.dim = true;
                } else if *active {
                    style.cell.bg = Color::from(input.palette.primary);
                    style.cell.fg = Color::from(input.palette.bg);
                    style.cell.modifiers.bold = true;
                }
            }
            SurfaceKind::Input { disabled, .. } => {
                if style.height == Val::Auto {
                    style.height = Val::Px(1.0);
                }
                if *disabled {
                    style.cell.modifiers.dim = true;
                }
            }
            SurfaceKind::Scroll { .. } => {
                style.overflow = Overflow::Scroll;
            }
            SurfaceKind::Modal { .. } => {
                style.position = PositionType::Absolute;
                style.left = Val::Percent(20.0);
                style.top = Val::Percent(15.0);
                if style.width == Val::Auto {
                    style.width = Val::Percent(60.0);
                }
            }
            SurfaceKind::Divider { vertical } => {
                let (default_w, default_h) = if *vertical {
                    (Val::Px(1.0), Val::Percent(100.0))
                } else {
                    (Val::Percent(100.0), Val::Px(1.0))
                };
                if style.width == Val::Auto {
                    style.width = default_w;
                }
                if style.height == Val::Auto {
                    style.height = default_h;
                }
            }
            SurfaceKind::Box | SurfaceKind::Text(_) | SurfaceKind::MatrixRain { .. } => {}
        }
        style
    }
}

impl From<SurfaceTranslation<'_>> for NodeSpec {
    fn from(input: SurfaceTranslation<'_>) -> Self {
        let spec = input.spec;
        let style = TuiStyle::from(SurfaceKindStyle(input));
        let (kind, focusable) = match &spec.kind {
            SurfaceKind::Box => (NodeKind::Box, spec.focusable),
            SurfaceKind::Text(text) => (NodeKind::Text(text.clone()), false),
            SurfaceKind::Button { disabled, .. } => (NodeKind::Box, spec.focusable && !*disabled),
            SurfaceKind::Input {
                value,
                placeholder,
                caret,
                multiline,
                focused,
                disabled,
            } => (
                NodeKind::TextInput {
                    value: value.clone(),
                    placeholder: placeholder.clone(),
                    caret: *caret,
                    multiline: *multiline,
                    focused: *focused && !*disabled,
                },
                spec.focusable && !*disabled,
            ),
            SurfaceKind::Scroll {
                scroll_x,
                scroll_y,
                scrollbar,
            } => (
                NodeKind::ScrollView {
                    scroll_x: *scroll_x,
                    scroll_y: *scroll_y,
                    scrollbar: *scrollbar,
                },
                false,
            ),
            SurfaceKind::Modal { backdrop } => (
                NodeKind::Modal {
                    backdrop: *backdrop,
                },
                true,
            ),
            SurfaceKind::Divider { vertical } => (
                NodeKind::Rule {
                    vertical: *vertical,
                },
                false,
            ),
            SurfaceKind::MatrixRain { tick } => (NodeKind::MatrixRain { tick: *tick }, false),
        };
        Self {
            kind,
            id: spec.id.clone(),
            focusable,
            style,
        }
    }
}

impl From<TuiKeyModifiers> for SurfaceKeyModifiers {
    fn from(value: TuiKeyModifiers) -> Self {
        Self {
            ctrl: value.ctrl,
            alt: value.alt,
            shift: value.shift,
            super_key: value.super_key,
        }
    }
}

impl From<TuiKeyCode> for SurfaceKeyCode {
    fn from(value: TuiKeyCode) -> Self {
        match value {
            TuiKeyCode::Char(ch) => Self::Char(ch),
            TuiKeyCode::Enter => Self::Enter,
            TuiKeyCode::Esc => Self::Escape,
            TuiKeyCode::Backspace => Self::Backspace,
            TuiKeyCode::Tab => Self::Tab,
            TuiKeyCode::BackTab => Self::BackTab,
            TuiKeyCode::Up => Self::Up,
            TuiKeyCode::Down => Self::Down,
            TuiKeyCode::Left => Self::Left,
            TuiKeyCode::Right => Self::Right,
            TuiKeyCode::Home => Self::Home,
            TuiKeyCode::End => Self::End,
            TuiKeyCode::PageUp => Self::PageUp,
            TuiKeyCode::PageDown => Self::PageDown,
            TuiKeyCode::Delete => Self::Delete,
            TuiKeyCode::Function(n) => Self::Function(n),
        }
    }
}

impl From<TuiKeyEvent> for SurfaceKeyEvent {
    fn from(value: TuiKeyEvent) -> Self {
        Self {
            code: SurfaceKeyCode::from(value.code),
            modifiers: SurfaceKeyModifiers::from(value.modifiers),
            repeat: value.repeat,
        }
    }
}

impl From<TuiMouseButton> for SurfacePointerButton {
    fn from(value: TuiMouseButton) -> Self {
        match value {
            TuiMouseButton::Left => Self::Primary,
            TuiMouseButton::Right => Self::Secondary,
            TuiMouseButton::Middle => Self::Auxiliary,
        }
    }
}

impl TryFrom<TuiMouseEvent> for SurfacePointerEvent {
    type Error = ();

    fn try_from(value: TuiMouseEvent) -> Result<Self, Self::Error> {
        let kind = match value.kind {
            TuiMouseKind::Down(button) => {
                SurfacePointerKind::Down(SurfacePointerButton::from(button))
            }
            TuiMouseKind::Up(button) => SurfacePointerKind::Up(SurfacePointerButton::from(button)),
            TuiMouseKind::Drag(button) => {
                SurfacePointerKind::Drag(SurfacePointerButton::from(button))
            }
            TuiMouseKind::Move => SurfacePointerKind::Move,
            TuiMouseKind::ScrollUp | TuiMouseKind::ScrollDown => return Err(()),
        };
        Ok(Self {
            kind,
            x: f32::from(value.col),
            y: f32::from(value.row),
            modifiers: SurfaceKeyModifiers::from(value.modifiers),
        })
    }
}

impl From<ScrollWheelEvent> for SurfaceWheelEvent {
    fn from(value: ScrollWheelEvent) -> Self {
        Self {
            delta_x: 0.0,
            delta_y: f32::from(value.delta_y),
            x: f32::from(value.col),
            y: f32::from(value.row),
        }
    }
}

impl From<TextChangeEvent> for SurfaceTextChange {
    fn from(value: TextChangeEvent) -> Self {
        Self {
            value: value.value,
            caret: value.caret,
        }
    }
}

impl From<SurfaceInsets> for EdgeInsets {
    fn from(value: SurfaceInsets) -> Self {
        Self {
            left: value.left,
            right: value.right,
            top: value.top,
            bottom: value.bottom,
        }
    }
}
