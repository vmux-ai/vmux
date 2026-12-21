use std::fmt::Write as _;

use vmux_api::terminal::{
    FLAG_BLINK, FLAG_BOLD, FLAG_DASHED_UNDERLINE, FLAG_DIM, FLAG_DOTTED_UNDERLINE,
    FLAG_DOUBLE_UNDERLINE, FLAG_HIDDEN, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH,
    FLAG_UNDERCURL, FLAG_UNDERLINE, LinkRange, TermColor, TermLine,
};

use crate::theme::{Palette, Rgb, Theme};

use super::FrameRenderer;

impl FrameRenderer<'_> {
    pub(super) fn blank_term_line(cols: usize, palette: Palette, paint_bg: bool) -> String {
        if paint_bg {
            let Rgb(r, g, b) = palette.bg;
            format!("\x1b[48;2;{r};{g};{b}m{}", " ".repeat(cols))
        } else {
            " ".repeat(cols)
        }
    }

    pub(super) fn render_term_line(
        line: &TermLine,
        max_cols: usize,
        palette: Palette,
        color: bool,
        paint_bg: bool,
        dimmed: bool,
        selection: Option<(usize, usize)>,
    ) -> String {
        TermLinePainter {
            palette,
            color,
            paint_bg,
            dimmed,
            selection,
        }
        .render(line, max_cols)
    }
}

struct Osc8LinkTracker<'a> {
    links: &'a [LinkRange],
    active: Option<&'a str>,
}

impl<'a> Osc8LinkTracker<'a> {
    fn sync(&mut self, out: &mut String, col: usize) {
        let next = self
            .links
            .iter()
            .find(|l| col >= usize::from(l.start_col) && col <= usize::from(l.end_col))
            .map(|l| l.url.as_str());
        if next != self.active {
            if self.active.is_some() {
                out.push_str("\x1b]8;;\x1b\\");
            }
            if let Some(url) = next {
                let _ = write!(out, "\x1b]8;;{url}\x1b\\");
            }
            self.active = next;
        }
    }

    fn close(&mut self, out: &mut String) {
        if self.active.take().is_some() {
            out.push_str("\x1b]8;;\x1b\\");
        }
    }
}

struct TermLinePainter {
    palette: Palette,
    color: bool,
    paint_bg: bool,
    dimmed: bool,
    selection: Option<(usize, usize)>,
}

impl TermLinePainter {
    fn render(&self, line: &TermLine, max_cols: usize) -> String {
        let mut out = String::new();
        let bg_code = if self.paint_bg {
            let Rgb(r, g, b) = self.palette.bg;
            format!("\x1b[48;2;{r};{g};{b}m")
        } else {
            String::new()
        };
        let sel_code = if self.color {
            let (Rgb(fr, fg, fb), Rgb(br, bg, bb)) = (self.palette.bg, self.palette.primary);
            format!("\x1b[0;38;2;{fr};{fg};{fb};48;2;{br};{bg};{bb}m")
        } else {
            "\x1b[7m".to_string()
        };
        if self.paint_bg {
            out.push_str(&bg_code);
        }
        let mut col = 0usize;
        let mut links = Osc8LinkTracker {
            links: &line.links,
            active: None,
        };
        for span in &line.spans {
            self.write_spaces(
                &mut out,
                &mut col,
                usize::from(span.col).min(max_cols),
                &bg_code,
                &sel_code,
            );
            if col >= max_cols {
                break;
            }
            let mut span_style = String::new();
            if self.color {
                TermSpanStyle {
                    palette: self.palette,
                    paint_bg: self.paint_bg,
                    dimmed: self.dimmed,
                }
                .write_span_style(
                    &mut span_style,
                    &span.fg,
                    &span.bg,
                    span.flags,
                    span.underline_color.as_ref(),
                    &span.text,
                );
                out.push_str(&span_style);
            }
            let mut in_sel = false;
            for ch in span.text.chars() {
                let w = Theme::char_width(ch);
                if col + w > max_cols {
                    break;
                }
                links.sync(&mut out, col);
                let selected = self.selection.is_some_and(|(lo, hi)| col >= lo && col < hi);
                if selected != in_sel {
                    out.push_str(if selected {
                        &sel_code
                    } else if self.color {
                        &span_style
                    } else {
                        "\x1b[0m"
                    });
                    in_sel = selected;
                }
                out.push(ch);
                col += w;
            }
            links.close(&mut out);
            if self.color || in_sel {
                out.push_str("\x1b[0m");
                if self.paint_bg {
                    out.push_str(&bg_code);
                }
            }
        }
        self.write_spaces(&mut out, &mut col, max_cols, &bg_code, &sel_code);
        out
    }

    fn write_spaces(&self, out: &mut String, col: &mut usize, until: usize, bg: &str, sel: &str) {
        while *col < until {
            if self
                .selection
                .is_some_and(|(lo, hi)| *col >= lo && *col < hi)
            {
                let _ = write!(out, "{sel} \x1b[0m{bg}");
            } else {
                out.push(' ');
            }
            *col += 1;
        }
    }
}

struct SgrFlags(u16);

impl SgrFlags {
    fn write_attrs(self, out: &mut String, paint_bg: bool) {
        let flags = self.0;
        if flags & FLAG_BOLD != 0 {
            out.push_str(";1");
        }
        if flags & FLAG_DIM != 0 && !paint_bg {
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
    }
}

struct TermSpanStyle {
    palette: Palette,
    paint_bg: bool,
    dimmed: bool,
}

impl TermSpanStyle {
    fn is_block_graphic(text: &str) -> bool {
        let mut saw_visible = false;
        for ch in text.chars() {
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

    fn resolve_term_color(&self, color: &TermColor) -> Option<Rgb> {
        match *color {
            TermColor::Default => None,
            TermColor::Indexed(index) => Some(self.palette.ansi(index)),
            TermColor::Rgb(r, g, b) => Some(Rgb(r, g, b)),
        }
    }

    fn write_span_style(
        &self,
        out: &mut String,
        fg: &TermColor,
        bg: &TermColor,
        flags: u16,
        underline_color: Option<&TermColor>,
        text: &str,
    ) {
        let is_dim = flags & FLAG_DIM != 0;
        let preserve_exact = !matches!(bg, TermColor::Default) || Self::is_block_graphic(text);
        out.push_str("\x1b[0");
        SgrFlags(flags).write_attrs(out, self.paint_bg);
        if let Some(ul) = underline_color
            && let Some(Rgb(r, g, b)) = self.resolve_term_color(ul)
        {
            let _ = write!(out, ";58:2::{r}:{g}:{b}");
        }
        let resolved_bg = self
            .resolve_term_color(bg)
            .or_else(|| self.paint_bg.then_some(self.palette.bg));
        let effective_bg = resolved_bg.unwrap_or(self.palette.bg);
        let resolved_fg = self
            .resolve_term_color(fg)
            .or_else(|| self.paint_bg.then_some(self.palette.fg));
        if let Some(mut fg_rgb) = resolved_fg {
            if self.paint_bg && !preserve_exact {
                if is_dim {
                    fg_rgb = fg_rgb.lerp(effective_bg, 22, 100).ensure_contrast(
                        effective_bg,
                        self.palette.fg,
                        3.2,
                    );
                } else {
                    fg_rgb = fg_rgb.ensure_contrast(effective_bg, self.palette.fg, 4.5);
                }
            } else if self.paint_bg && is_dim {
                fg_rgb = fg_rgb.lerp(effective_bg, 22, 100);
            }
            if self.dimmed {
                fg_rgb = fg_rgb.lerp(effective_bg, 18, 100);
            }
            let Rgb(r, g, b) = fg_rgb;
            let _ = write!(out, ";38;2;{r};{g};{b}");
        }
        if let Some(Rgb(r, g, b)) = resolved_bg {
            let _ = write!(out, ";48;2;{r};{g};{b}");
        }
        out.push('m');
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemePreset;

    #[test]
    fn lifts_low_contrast_fg_colors_against_theme_bg_while_preserving_hidden_cells() {
        let palette = ThemePreset::Nord.palette();
        let style = TermSpanStyle {
            palette,
            paint_bg: true,
            dimmed: false,
        };
        let dark_green = TermColor::Rgb(28, 92, 68);
        let mut out = String::new();
        style.write_span_style(&mut out, &dark_green, &TermColor::Default, 0, None, "hello");
        let fg_part = out.split(";38;2;").nth(1).unwrap();
        let nums: Vec<u8> = fg_part
            .split([';', 'm'])
            .take(3)
            .map(|n| n.parse().unwrap())
            .collect();
        let lifted = Rgb(nums[0], nums[1], nums[2]);
        assert!(
            lifted.contrast_ratio(palette.bg) >= 4.5,
            "expected >= 4.5 contrast, got {:.2} for {lifted:?}",
            lifted.contrast_ratio(palette.bg)
        );

        let mut dim_out = String::new();
        style.write_span_style(
            &mut dim_out,
            &dark_green,
            &TermColor::Default,
            FLAG_DIM,
            None,
            "hello",
        );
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
        assert!(dim_fg.contrast_ratio(palette.bg) >= 3.2);
    }

    #[test]
    fn preserves_exact_rgb_for_half_block_graphics_and_explicit_backgrounds() {
        let palette = ThemePreset::Nord.palette();
        let style = TermSpanStyle {
            palette,
            paint_bg: true,
            dimmed: false,
        };

        let top = TermColor::Rgb(56, 189, 248);
        let bottom = TermColor::Rgb(52, 180, 242);
        let mut half_block = String::new();
        style.write_span_style(&mut half_block, &top, &bottom, 0, None, "▀");
        assert!(half_block.contains(";38;2;56;189;248;48;2;52;180;242m"));

        let dark_pixel = TermColor::Rgb(37, 99, 235);
        let mut edge_block = String::new();
        style.write_span_style(
            &mut edge_block,
            &dark_pixel,
            &TermColor::Default,
            0,
            None,
            "▄",
        );
        assert!(edge_block.contains(";38;2;37;99;235;"));

        let mut explicit_bg_text = String::new();
        style.write_span_style(&mut explicit_bg_text, &top, &bottom, 0, None, "badge");
        assert!(explicit_bg_text.contains(";38;2;56;189;248;48;2;52;180;242m"));
    }

    #[test]
    fn renders_sgr_undercurl_colored_underline_blink_hidden_and_osc8_links() {
        let palette = ThemePreset::Nord.palette();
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
        let rendered = FrameRenderer::render_term_line(&line, 10, palette, true, true, false, None);
        assert!(rendered.contains(";4:3"));
        assert!(rendered.contains(";5"));
        assert!(rendered.contains(";8"));
        assert!(rendered.contains(";58:2::200:50:80"));
        assert!(rendered.contains("\x1b]8;;https://vmux.ai\x1b\\"));
        assert!(rendered.contains("\x1b]8;;\x1b\\"));
    }
}
