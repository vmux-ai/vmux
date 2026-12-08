use std::fmt::Write as _;

use vmux_api::terminal::{
    FLAG_BOLD, FLAG_DIM, FLAG_INVERSE, FLAG_ITALIC, FLAG_STRIKETHROUGH, FLAG_UNDERLINE, TermColor,
    TermLine,
};

use crate::theme::{Palette, Rgb, Theme};

use super::RenderedFrame;

impl RenderedFrame {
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
    ) -> String {
        let mut out = String::new();
        let bg_code = if paint_bg {
            let Rgb(r, g, b) = palette.bg;
            format!("\x1b[48;2;{r};{g};{b}m")
        } else {
            String::new()
        };
        if paint_bg {
            out.push_str(&bg_code);
        }
        let mut col = 0usize;
        for span in &line.spans {
            let start = usize::from(span.col);
            if start > col && col < max_cols {
                let gap = start.min(max_cols) - col;
                out.push_str(&" ".repeat(gap));
                col += gap;
            }
            if col >= max_cols {
                break;
            }
            if color {
                TermSpanStyle(palette)
                    .write_span_style(&mut out, &span.fg, &span.bg, span.flags, paint_bg, dimmed);
            }
            for ch in span.text.chars() {
                let w = Theme::char_width(ch);
                if col + w > max_cols {
                    break;
                }
                out.push(ch);
                col += w;
            }
            if color {
                out.push_str("\x1b[0m");
                if paint_bg {
                    out.push_str(&bg_code);
                }
            }
        }
        if col < max_cols {
            out.push_str(&" ".repeat(max_cols - col));
        }
        out
    }
}

struct TermSpanStyle(Palette);

impl TermSpanStyle {
    fn resolve_term_color(&self, color: &TermColor) -> Option<Rgb> {
        match *color {
            TermColor::Default => None,
            TermColor::Indexed(index) => Some(self.0.ansi(index)),
            TermColor::Rgb(r, g, b) => Some(Rgb(r, g, b)),
        }
    }

    fn write_span_style(
        &self,
        out: &mut String,
        fg: &TermColor,
        bg: &TermColor,
        flags: u16,
        paint_bg: bool,
        dimmed: bool,
    ) {
        let is_dim = flags & FLAG_DIM != 0;
        out.push_str("\x1b[0");
        if flags & FLAG_BOLD != 0 {
            out.push_str(";1");
        }
        if is_dim && !paint_bg {
            out.push_str(";2");
        }
        if flags & FLAG_ITALIC != 0 {
            out.push_str(";3");
        }
        if flags & FLAG_UNDERLINE != 0 {
            out.push_str(";4");
        }
        if flags & FLAG_INVERSE != 0 {
            out.push_str(";7");
        }
        if flags & FLAG_STRIKETHROUGH != 0 {
            out.push_str(";9");
        }
        let resolved_bg = self
            .resolve_term_color(bg)
            .or_else(|| paint_bg.then_some(self.0.bg));
        let effective_bg = resolved_bg.unwrap_or(self.0.bg);
        let resolved_fg = self
            .resolve_term_color(fg)
            .or_else(|| paint_bg.then_some(self.0.fg));
        if let Some(mut fg_rgb) = resolved_fg {
            if paint_bg {
                if is_dim {
                    fg_rgb = fg_rgb.lerp(effective_bg, 22, 100).ensure_contrast(
                        effective_bg,
                        self.0.fg,
                        3.2,
                    );
                } else {
                    fg_rgb = fg_rgb.ensure_contrast(effective_bg, self.0.fg, 4.5);
                }
            }
            if dimmed {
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
        let dark_green = TermColor::Rgb(28, 92, 68);
        let mut out = String::new();
        TermSpanStyle(palette).write_span_style(
            &mut out,
            &dark_green,
            &TermColor::Default,
            0,
            true,
            false,
        );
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
        TermSpanStyle(palette).write_span_style(
            &mut dim_out,
            &dark_green,
            &TermColor::Default,
            FLAG_DIM,
            true,
            false,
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
}
