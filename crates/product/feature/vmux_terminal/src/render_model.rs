use std::fmt::Write;

use crate::event::{
    FLAG_BLINK, FLAG_BOLD, FLAG_DASHED_UNDERLINE, FLAG_DIM, FLAG_DOTTED_UNDERLINE,
    FLAG_DOUBLE_UNDERLINE, FLAG_HIDDEN, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH,
    FLAG_UNDERCURL, FLAG_UNDERLINE, TermColor, TermSpan,
};
use vmux_api::terminal::CursorStyle;
use vmux_ui::cn::cn;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SpanBackgroundOverlay {
    pub(crate) class: String,
    pub(crate) style: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct TermSpanPresentation {
    pub(crate) classes: String,
    pub(crate) style: String,
    pub(crate) background: Option<SpanBackgroundOverlay>,
    suggestion: bool,
}

impl TermSpanPresentation {
    #[cfg(test)]
    pub(crate) fn new(span: &TermSpan) -> Self {
        let mut presentation = Self::foreground(span);
        presentation.background = Self::background_overlay(span);
        presentation
    }

    pub(crate) fn foreground(span: &TermSpan) -> Self {
        let inverse = span.flags & FLAG_INVERSE != 0;
        let foreground = if inverse { &span.bg } else { &span.fg };
        let mut classes = String::new();
        match foreground {
            TermColor::Default if inverse => classes.push_str("text-term-bg"),
            TermColor::Indexed(index) => {
                let _ = write!(classes, "text-ansi-{index}");
            }
            _ => {}
        }
        for (flag, name) in [
            (FLAG_BOLD, "font-bold"),
            (FLAG_ITALIC, "italic"),
            (FLAG_UNDERLINE, "underline"),
            (FLAG_UNDERCURL, "underline decoration-wavy"),
            (FLAG_DOUBLE_UNDERLINE, "underline decoration-double"),
            (FLAG_DOTTED_UNDERLINE, "underline decoration-dotted"),
            (FLAG_DASHED_UNDERLINE, "underline decoration-dashed"),
            (FLAG_STRIKETHROUGH, "line-through"),
            (FLAG_DIM, "opacity-50"),
            (FLAG_BLINK, "animate-pulse"),
            (FLAG_HIDDEN, "opacity-0"),
        ] {
            if span.flags & flag != 0 {
                if !classes.is_empty() {
                    classes.push(' ');
                }
                classes.push_str(name);
            }
        }
        let mut style = match foreground {
            TermColor::Rgb(red, green, blue) => format!("color:rgb({red},{green},{blue});"),
            _ => String::new(),
        };
        if let Some(ul_color) = &span.underline_color {
            match ul_color {
                TermColor::Rgb(red, green, blue) => {
                    let _ = write!(style, "text-decoration-color:rgb({red},{green},{blue});");
                }
                TermColor::Indexed(index) => {
                    let _ = write!(style, "text-decoration-color:var(--ansi-{index});");
                }
                TermColor::Default => {}
            }
        }
        Self {
            classes,
            style,
            background: None,
            suggestion: span.flags & FLAG_DIM != 0 || matches!(span.fg, TermColor::Indexed(8)),
        }
    }

    pub(crate) fn background_overlay(span: &TermSpan) -> Option<SpanBackgroundOverlay> {
        let inverse = span.flags & FLAG_INVERSE != 0;
        let background = if inverse { &span.fg } else { &span.bg };
        if matches!(background, TermColor::Default) && !inverse {
            return None;
        }
        let width = if span.grid_cols > 0 {
            span.grid_cols
        } else {
            span.text.chars().count() as u16
        };
        if width == 0 {
            return None;
        }
        let mut class = String::from("absolute top-0 bottom-0 z-0 pointer-events-none");
        let mut style = format!(
            "left:calc(var(--cw, 1ch) * {});width:calc(var(--cw, 1ch) * {});",
            span.col, width
        );
        match background {
            TermColor::Default => class.push_str(" bg-term-fg"),
            TermColor::Indexed(index) => {
                let _ = write!(class, " bg-ansi-{index}");
            }
            TermColor::Rgb(red, green, blue) => {
                let _ = write!(style, "background:rgb({red},{green},{blue});");
            }
        }
        Some(SpanBackgroundOverlay { class, style })
    }

    pub(crate) fn cursor(&self, style: CursorStyle) -> (String, String) {
        if self.suggestion {
            let cursor_class = match style {
                CursorStyle::Underline => "border-b-2 border-term-cursor",
                CursorStyle::Bar => "border-l-2 border-term-cursor",
                CursorStyle::Block => "bg-term-cursor",
            };
            let classes = cn([self.classes.as_str(), cursor_class]);
            return (classes, self.style.clone());
        }

        let (classes, style) = match style {
            CursorStyle::Underline => ("border-b-2 border-term-cursor".to_string(), ""),
            CursorStyle::Bar => ("border-l-2 border-term-cursor".to_string(), ""),
            CursorStyle::Block => ("bg-term-cursor".to_string(), "color:var(--term-bg);"),
        };
        (classes, style.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::FLAG_DIM;

    #[test]
    fn block_suggestion_cursor_keeps_suggestion_text_color() {
        let span = TermSpan {
            text: "azi".into(),
            fg: TermColor::Indexed(8),
            ..TermSpan::default()
        };
        let presentation = TermSpanPresentation::new(&span);
        let (cursor_classes, cursor_style) = presentation.cursor(CursorStyle::Block);

        assert!(cursor_classes.contains("text-ansi-8"));
        assert!(cursor_classes.contains("bg-term-cursor"));
        assert!(!cursor_classes.contains("border-b-2"));
        assert!(!cursor_style.contains("animation:"));
        assert!(!cursor_style.contains("color:var(--term-bg)"));
    }

    #[test]
    fn dim_suggestion_cursor_keeps_opacity_class() {
        let span = TermSpan {
            text: "azi".into(),
            fg: TermColor::Default,
            flags: FLAG_DIM,
            ..TermSpan::default()
        };
        let presentation = TermSpanPresentation::new(&span);
        let (cursor_classes, cursor_style) = presentation.cursor(CursorStyle::Block);

        assert!(cursor_classes.contains("opacity-50"));
        assert!(!cursor_style.contains("animation:"));
    }

    #[test]
    fn block_cursor_has_static_inverse_colors() {
        let presentation = TermSpanPresentation::new(&TermSpan::default());
        let (cursor_classes, cursor_style) = presentation.cursor(CursorStyle::Block);

        assert_eq!(cursor_classes, "bg-term-cursor");
        assert_eq!(cursor_style, "color:var(--term-bg);");
    }

    #[test]
    fn background_overlay_preserves_full_width_rgb_highlight() {
        let span = TermSpan {
            text: "selected".into(),
            bg: TermColor::Rgb(32, 80, 160),
            col: 4,
            grid_cols: 20,
            ..TermSpan::default()
        };

        let overlay = TermSpanPresentation::new(&span)
            .background
            .expect("rgb bg should draw overlay");

        assert!(overlay.class.contains("absolute top-0 bottom-0"));
        assert!(overlay.class.contains("z-0"));
        assert!(overlay.style.contains("left:calc(var(--cw, 1ch) * 4)"));
        assert!(overlay.style.contains("width:calc(var(--cw, 1ch) * 20)"));
        assert!(overlay.style.contains("background:rgb(32,80,160)"));
    }

    #[test]
    fn background_overlay_preserves_indexed_highlight() {
        let span = TermSpan {
            text: "selected".into(),
            bg: TermColor::Indexed(4),
            col: 1,
            grid_cols: 80,
            ..TermSpan::default()
        };

        let overlay = TermSpanPresentation::new(&span)
            .background
            .expect("indexed bg should draw overlay");

        assert!(overlay.class.contains("bg-ansi-4"));
        assert!(overlay.style.contains("width:calc(var(--cw, 1ch) * 80)"));
    }

    #[test]
    fn rgb_background_renders_only_in_overlay() {
        let span = TermSpan {
            text: "selected".into(),
            bg: TermColor::Rgb(32, 80, 160),
            ..TermSpan::default()
        };

        let presentation = TermSpanPresentation::new(&span);
        assert!(!presentation.style.contains("background:"));
        assert!(presentation.background.is_some());
    }

    #[test]
    fn indexed_background_renders_only_in_overlay() {
        let span = TermSpan {
            text: "selected".into(),
            bg: TermColor::Indexed(4),
            ..TermSpan::default()
        };

        let presentation = TermSpanPresentation::new(&span);
        assert!(!presentation.classes.contains("bg-ansi-4"));
        assert!(presentation.background.is_some());
    }

    #[test]
    fn inverse_default_background_renders_only_in_overlay() {
        let span = TermSpan {
            text: "selected".into(),
            flags: FLAG_INVERSE,
            ..TermSpan::default()
        };

        let presentation = TermSpanPresentation::new(&span);
        assert!(!presentation.classes.contains("bg-term-fg"));
        assert!(presentation.background.is_some());
    }

    #[test]
    fn foreground_and_background_overlay_match_full_presentation() {
        let cases = [
            TermSpan {
                text: "plain".into(),
                ..TermSpan::default()
            },
            TermSpan {
                text: "styled".into(),
                fg: TermColor::Indexed(3),
                bg: TermColor::Rgb(10, 20, 30),
                flags: FLAG_BOLD | FLAG_ITALIC | FLAG_UNDERLINE | FLAG_STRIKETHROUGH | FLAG_DIM,
                col: 5,
                grid_cols: 6,
                underline_color: None,
            },
            TermSpan {
                text: "inverted".into(),
                fg: TermColor::Rgb(1, 2, 3),
                bg: TermColor::Indexed(7),
                flags: FLAG_INVERSE,
                col: 2,
                grid_cols: 8,
                underline_color: None,
            },
        ];

        for span in &cases {
            let full = TermSpanPresentation::new(span);
            let fg = TermSpanPresentation::foreground(span);
            let bg = TermSpanPresentation::background_overlay(span);
            assert_eq!(fg.classes, full.classes);
            assert_eq!(fg.style, full.style);
            assert_eq!(bg, full.background);
        }
        assert!(TermSpanPresentation::background_overlay(&cases[0]).is_none());
        assert!(
            TermSpanPresentation::foreground(&cases[0])
                .classes
                .is_empty()
        );
        assert!(TermSpanPresentation::foreground(&cases[0]).style.is_empty());
    }

    #[test]
    fn renders_undercurl_colored_underline_blink_and_hidden_flags() {
        let span = TermSpan {
            text: "diag".into(),
            flags: FLAG_UNDERCURL | FLAG_BLINK | FLAG_HIDDEN,
            underline_color: Some(TermColor::Rgb(220, 40, 60)),
            ..TermSpan::default()
        };
        let pres = TermSpanPresentation::foreground(&span);
        assert!(pres.classes.contains("decoration-wavy"));
        assert!(pres.classes.contains("animate-pulse"));
        assert!(pres.classes.contains("opacity-0"));
        assert!(pres.style.contains("text-decoration-color:rgb(220,40,60);"));
    }
}
