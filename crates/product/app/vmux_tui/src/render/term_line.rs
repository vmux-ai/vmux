use std::fmt::Write as _;

use vmux_api::terminal::{
    FLAG_BLINK, FLAG_BOLD, FLAG_DASHED_UNDERLINE, FLAG_DIM, FLAG_DOTTED_UNDERLINE,
    FLAG_DOUBLE_UNDERLINE, FLAG_HIDDEN, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH,
    FLAG_UNDERCURL, FLAG_UNDERLINE, LinkRange, TermColor, TermLine,
};

use crate::theme::{DisplayWidth, Palette, Rgb};

struct Osc8LinkSync<'a, 'b> {
    out: &'a mut String,
    links: &'b [LinkRange],
    active: &'a mut Option<&'b str>,
    col: usize,
}

impl From<Osc8LinkSync<'_, '_>> for () {
    fn from(sync: Osc8LinkSync<'_, '_>) -> Self {
        let next = sync
            .links
            .iter()
            .find(|l| sync.col >= usize::from(l.start_col) && sync.col <= usize::from(l.end_col))
            .map(|l| l.url.as_str());
        if next != *sync.active {
            if sync.active.is_some() {
                sync.out.push_str("\x1b]8;;\x1b\\");
            }
            if let Some(url) = next {
                let _ = write!(sync.out, "\x1b]8;;{url}\x1b\\");
            }
            *sync.active = next;
        }
    }
}

struct TermLineSpaces<'a> {
    out: &'a mut String,
    col: &'a mut usize,
    until: usize,
    bg: &'a str,
    sel: &'a str,
    selection: Option<(usize, usize)>,
}

impl From<TermLineSpaces<'_>> for () {
    fn from(spaces: TermLineSpaces<'_>) -> Self {
        while *spaces.col < spaces.until {
            if spaces
                .selection
                .is_some_and(|(lo, hi)| *spaces.col >= lo && *spaces.col < hi)
            {
                let _ = write!(spaces.out, "{} \x1b[0m{}", spaces.sel, spaces.bg);
            } else {
                spaces.out.push(' ');
            }
            *spaces.col += 1;
        }
    }
}

pub(super) struct BlankTermLine {
    pub(super) cols: usize,
    pub(super) palette: Palette,
    pub(super) paint_bg: bool,
}

impl From<BlankTermLine> for String {
    fn from(blank: BlankTermLine) -> Self {
        if !blank.paint_bg {
            return " ".repeat(blank.cols);
        }
        let Rgb(r, g, b) = blank.palette.bg;
        format!("\x1b[48;2;{r};{g};{b}m{}", " ".repeat(blank.cols))
    }
}

pub(super) struct TermLinePainter<'a> {
    pub(super) palette: Palette,
    pub(super) color: bool,
    pub(super) paint_bg: bool,
    pub(super) dimmed: bool,
    pub(super) selection: Option<(usize, usize)>,
    pub(super) line: &'a TermLine,
    pub(super) max_cols: usize,
}

impl From<TermLinePainter<'_>> for String {
    fn from(painter: TermLinePainter<'_>) -> Self {
        let mut out = String::new();
        let bg_code = if painter.paint_bg {
            let Rgb(r, g, b) = painter.palette.bg;
            format!("\x1b[48;2;{r};{g};{b}m")
        } else {
            String::new()
        };
        let sel_code = if painter.color {
            let (Rgb(fr, fg, fb), Rgb(br, bg, bb)) = (painter.palette.bg, painter.palette.primary);
            format!("\x1b[0;38;2;{fr};{fg};{fb};48;2;{br};{bg};{bb}m")
        } else {
            "\x1b[7m".to_string()
        };
        out.push_str(&bg_code);
        let mut col = 0usize;
        let mut active_link = None;
        for span in &painter.line.spans {
            let () = TermLineSpaces {
                out: &mut out,
                col: &mut col,
                until: usize::from(span.col).min(painter.max_cols),
                bg: &bg_code,
                sel: &sel_code,
                selection: painter.selection,
            }
            .into();
            if col >= painter.max_cols {
                break;
            }
            let span_style = if painter.color {
                let styled = Self::from(TermSpanStyle {
                    palette: painter.palette,
                    paint_bg: painter.paint_bg,
                    dimmed: painter.dimmed,
                    fg: &span.fg,
                    bg: &span.bg,
                    flags: span.flags,
                    underline_color: span.underline_color.as_ref(),
                    text: &span.text,
                });
                out.push_str(&styled);
                styled
            } else {
                Self::new()
            };
            let mut in_sel = false;
            for ch in span.text.chars() {
                let w = DisplayWidth::from(ch).0;
                if col + w > painter.max_cols {
                    break;
                }
                let () = Osc8LinkSync {
                    out: &mut out,
                    links: &painter.line.links,
                    active: &mut active_link,
                    col,
                }
                .into();
                let selected = painter
                    .selection
                    .is_some_and(|(lo, hi)| col >= lo && col < hi);
                if selected != in_sel {
                    let seq = if selected {
                        sel_code.as_str()
                    } else if painter.color {
                        span_style.as_str()
                    } else {
                        "\x1b[0m"
                    };
                    out.push_str(seq);
                    in_sel = selected;
                }
                out.push(ch);
                col += w;
            }
            if active_link.take().is_some() {
                out.push_str("\x1b]8;;\x1b\\");
            }
            if painter.color || in_sel {
                out.push_str("\x1b[0m");
                out.push_str(&bg_code);
            }
        }
        let () = TermLineSpaces {
            out: &mut out,
            col: &mut col,
            until: painter.max_cols,
            bg: &bg_code,
            sel: &sel_code,
            selection: painter.selection,
        }
        .into();
        out
    }
}

#[derive(Clone, Copy)]
struct SgrFlags {
    flags: u16,
    paint_bg: bool,
}

impl From<SgrFlags> for String {
    fn from(sgr: SgrFlags) -> Self {
        let mut out = Self::new();
        let flags = sgr.flags;
        if flags & FLAG_BOLD != 0 {
            out.push_str(";1");
        }
        if flags & FLAG_DIM != 0 && !sgr.paint_bg {
            out.push_str(";2");
        }
        if flags & FLAG_ITALIC != 0 {
            out.push_str(";3");
        }
        let ul = [
            (FLAG_UNDERCURL, ";4:3"),
            (FLAG_DOUBLE_UNDERLINE, ";4:2"),
            (FLAG_DOTTED_UNDERLINE, ";4:4"),
            (FLAG_DASHED_UNDERLINE, ";4:5"),
            (FLAG_UNDERLINE, ";4"),
        ];
        if let Some((_, seq)) = ul.iter().find(|(bit, _)| flags & *bit != 0) {
            out.push_str(seq);
        }
        for (bit, seq) in [
            (FLAG_BLINK, ";5"),
            (FLAG_INVERSE, ";7"),
            (FLAG_HIDDEN, ";8"),
            (FLAG_STRIKETHROUGH, ";9"),
        ] {
            if flags & bit != 0 {
                out.push_str(seq);
            }
        }
        out
    }
}

struct BlockGraphicText<'a>(&'a str);

impl From<BlockGraphicText<'_>> for bool {
    fn from(text: BlockGraphicText<'_>) -> Self {
        let mut saw_visible = false;
        for ch in text.0.chars() {
            if ch == ' ' {
                continue;
            }
            saw_visible = true;
            if !matches!(ch, '\u{2580}'..='\u{259F}' | '\u{1FB00}'..='\u{1FBFF}') {
                return false;
            }
        }
        saw_visible
    }
}

#[derive(Clone, Copy)]
struct ResolvedTermColor(Option<Rgb>);

impl From<(Palette, &TermColor)> for ResolvedTermColor {
    fn from((palette, color): (Palette, &TermColor)) -> Self {
        Self(match *color {
            TermColor::Default => None,
            TermColor::Indexed(index) => Some(Rgb::from((palette, index))),
            TermColor::Rgb(r, g, b) => Some(Rgb(r, g, b)),
        })
    }
}

struct TermSpanStyle<'a> {
    palette: Palette,
    paint_bg: bool,
    dimmed: bool,
    fg: &'a TermColor,
    bg: &'a TermColor,
    flags: u16,
    underline_color: Option<&'a TermColor>,
    text: &'a str,
}

impl From<TermSpanStyle<'_>> for String {
    fn from(style: TermSpanStyle<'_>) -> Self {
        let is_dim = style.flags & FLAG_DIM != 0;
        let preserve_exact =
            !matches!(style.bg, TermColor::Default) || bool::from(BlockGraphicText(style.text));
        let mut out = Self::from("\x1b[0");
        out.push_str(&Self::from(SgrFlags {
            flags: style.flags,
            paint_bg: style.paint_bg,
        }));
        if let Some(ul) = style.underline_color
            && let Some(Rgb(r, g, b)) = ResolvedTermColor::from((style.palette, ul)).0
        {
            let _ = write!(out, ";58:2::{r}:{g}:{b}");
        }
        let resolved_bg = ResolvedTermColor::from((style.palette, style.bg))
            .0
            .or_else(|| style.paint_bg.then_some(style.palette.bg));
        let effective_bg = resolved_bg.unwrap_or(style.palette.bg);
        let resolved_fg = ResolvedTermColor::from((style.palette, style.fg))
            .0
            .or_else(|| style.paint_bg.then_some(style.palette.fg));
        if let Some(mut fg_rgb) = resolved_fg {
            if style.paint_bg && !preserve_exact {
                if is_dim {
                    fg_rgb = Rgb::from((
                        Rgb::from((fg_rgb, effective_bg, 22, 100)),
                        effective_bg,
                        style.palette.fg,
                        3.2,
                    ));
                } else {
                    fg_rgb = Rgb::from((fg_rgb, effective_bg, style.palette.fg, 4.5));
                }
            } else if style.paint_bg && is_dim {
                fg_rgb = Rgb::from((fg_rgb, effective_bg, 22, 100));
            }
            if style.dimmed {
                fg_rgb = Rgb::from((fg_rgb, effective_bg, 18, 100));
            }
            let Rgb(r, g, b) = fg_rgb;
            let _ = write!(out, ";38;2;{r};{g};{b}");
        }
        if let Some(Rgb(r, g, b)) = resolved_bg {
            let _ = write!(out, ";48;2;{r};{g};{b}");
        }
        out.push('m');
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemePreset;

    fn contrast_ratio(a: Rgb, b: Rgb) -> f64 {
        let luminance = |rgb: Rgb| {
            let linear = |channel: u8| {
                let s = f64::from(channel) / 255.0;
                if s <= 0.03928 {
                    s / 12.92
                } else {
                    ((s + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * linear(rgb.0) + 0.7152 * linear(rgb.1) + 0.0722 * linear(rgb.2)
        };
        let la = luminance(a);
        let lb = luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn lifts_low_contrast_fg_colors_against_theme_bg_while_preserving_hidden_cells() {
        let palette = Palette::from(ThemePreset::Nord);
        let dark_green = TermColor::Rgb(28, 92, 68);
        let out = String::from(TermSpanStyle {
            palette,
            paint_bg: true,
            dimmed: false,
            fg: &dark_green,
            bg: &TermColor::Default,
            flags: 0,
            underline_color: None,
            text: "hello",
        });
        let fg_part = out.split(";38;2;").nth(1).unwrap();
        let nums: Vec<u8> = fg_part
            .split([';', 'm'])
            .take(3)
            .map(|n| n.parse().unwrap())
            .collect();
        let lifted = Rgb(nums[0], nums[1], nums[2]);
        assert!(
            contrast_ratio(lifted, palette.bg) >= 4.5,
            "expected >= 4.5 contrast, got {:.2} for {lifted:?}",
            contrast_ratio(lifted, palette.bg)
        );

        let dim_out = String::from(TermSpanStyle {
            palette,
            paint_bg: true,
            dimmed: false,
            fg: &dark_green,
            bg: &TermColor::Default,
            flags: FLAG_DIM,
            underline_color: None,
            text: "hello",
        });
        assert!(
            !dim_out.contains("\x1b[0;2"),
            "paint_bg dim text should blend cleanly without stacking host SGR 2"
        );
        let dim_nums: Vec<u8> = dim_out
            .split(";38;2;")
            .nth(1)
            .unwrap()
            .split([';', 'm'])
            .take(3)
            .map(|n| n.parse().unwrap())
            .collect();
        let dim_fg = Rgb(dim_nums[0], dim_nums[1], dim_nums[2]);
        assert!(contrast_ratio(dim_fg, palette.bg) >= 3.2);
    }

    #[test]
    fn preserves_exact_rgb_for_half_block_graphics_and_explicit_backgrounds() {
        let palette = Palette::from(ThemePreset::Nord);

        let top = TermColor::Rgb(56, 189, 248);
        let bottom = TermColor::Rgb(52, 180, 242);
        let half_block = String::from(TermSpanStyle {
            palette,
            paint_bg: true,
            dimmed: false,
            fg: &top,
            bg: &bottom,
            flags: 0,
            underline_color: None,
            text: "▀",
        });
        assert!(half_block.contains(";38;2;56;189;248;48;2;52;180;242m"));

        let dark_pixel = TermColor::Rgb(37, 99, 235);
        let edge_block = String::from(TermSpanStyle {
            palette,
            paint_bg: true,
            dimmed: false,
            fg: &dark_pixel,
            bg: &TermColor::Default,
            flags: 0,
            underline_color: None,
            text: "▄",
        });
        assert!(edge_block.contains(";38;2;37;99;235;"));

        let explicit_bg_text = String::from(TermSpanStyle {
            palette,
            paint_bg: true,
            dimmed: false,
            fg: &top,
            bg: &bottom,
            flags: 0,
            underline_color: None,
            text: "badge",
        });
        assert!(explicit_bg_text.contains(";38;2;56;189;248;48;2;52;180;242m"));
    }

    #[test]
    fn renders_sgr_undercurl_colored_underline_blink_hidden_and_osc8_links() {
        let palette = Palette::from(ThemePreset::Nord);
        let line = TermLine {
            spans: vec![vmux_api::terminal::TermSpan {
                text: "docs".into(),
                fg: TermColor::Default,
                bg: TermColor::Default,
                flags: FLAG_UNDERCURL | FLAG_BLINK | FLAG_HIDDEN,
                col: 0,
                grid_cols: 4,
                underline_color: Some(TermColor::Rgb(200, 50, 80)),
            }],
            links: vec![vmux_api::terminal::LinkRange {
                start_col: 0,
                end_col: 3,
                url: "https://vmux.ai".into(),
            }],
        };
        let rendered = String::from(TermLinePainter {
            palette,
            color: true,
            paint_bg: true,
            dimmed: false,
            selection: None,
            line: &line,
            max_cols: 10,
        });
        assert!(rendered.contains(";4:3"));
        assert!(rendered.contains(";5"));
        assert!(rendered.contains(";8"));
        assert!(rendered.contains(";58:2::200:50:80"));
        assert!(rendered.contains("\x1b]8;;https://vmux.ai\x1b\\"));
        assert!(rendered.contains("\x1b]8;;\x1b\\"));
    }
}
