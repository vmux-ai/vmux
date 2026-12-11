use crate::grid::{CellGrid, CellGridOps};
use crate::style::Color;

const CELL_W: u32 = 9;
const CELL_H: u32 = 18;
const PAD_X: u32 = 16;
const PAD_Y: u32 = 14;
const TITLEBAR_H: u32 = 34;

pub struct CellGridSvg<'a>(pub &'a CellGrid);

impl CellGridSvg<'_> {
    pub fn render(&self, title: &str) -> String {
        let cols = u32::from(self.0.cols);
        let rows = u32::from(self.0.rows);
        let canvas_w = cols * CELL_W + PAD_X * 2;
        let canvas_h = rows * CELL_H + PAD_Y * 2 + TITLEBAR_H;
        let mut out = String::with_capacity((cols * rows * 24) as usize);
        out.push_str(&format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{canvas_w}\" height=\"{canvas_h}\" viewBox=\"0 0 {canvas_w} {canvas_h}\">\n"
        ));
        out.push_str(&format!(
            "<rect x=\"0\" y=\"0\" width=\"{canvas_w}\" height=\"{canvas_h}\" rx=\"12\" fill=\"#1e1e2e\" stroke=\"#45475a\" stroke-width=\"1\"/>\n"
        ));
        out.push_str("<circle cx=\"20\" cy=\"17\" r=\"5.5\" fill=\"#f38ba8\"/>\n");
        out.push_str("<circle cx=\"38\" cy=\"17\" r=\"5.5\" fill=\"#f9e2af\"/>\n");
        out.push_str("<circle cx=\"56\" cy=\"17\" r=\"5.5\" fill=\"#a6e3a1\"/>\n");
        let mid_x = canvas_w / 2;
        out.push_str(&format!(
            "<text x=\"{mid_x}\" y=\"21\" text-anchor=\"middle\" font-family=\"ui-monospace,SFMono-Regular,Menlo,monospace\" font-size=\"12\" fill=\"#a6adc8\">{}</text>\n",
            SvgEscape(title).escaped()
        ));
        out.push_str(
            "<g font-family=\"ui-monospace,SFMono-Regular,Menlo,monospace\" font-size=\"13\">\n",
        );
        for y in 0..self.0.rows {
            let py = TITLEBAR_H + PAD_Y + u32::from(y) * CELL_H;
            for x in 0..self.0.cols {
                let Some(cell) = CellGridOps(self.0).cell(x, y) else {
                    continue;
                };
                if cell.continuation {
                    continue;
                }
                let px = PAD_X + u32::from(x) * CELL_W;
                let w = u32::from(cell.width.max(1)) * CELL_W;
                if let Some(bg) = SvgColor(cell.style.bg).hex() {
                    out.push_str(&format!(
                        "<rect x=\"{px}\" y=\"{py}\" width=\"{w}\" height=\"{CELL_H}\" fill=\"{bg}\"/>\n"
                    ));
                }
                if !cell.symbol.is_empty() && cell.symbol != " " {
                    let fg = SvgColor(cell.style.fg)
                        .hex()
                        .unwrap_or_else(|| "#cdd6f4".to_string());
                    let weight = if cell.style.modifiers.bold {
                        " font-weight=\"700\""
                    } else {
                        ""
                    };
                    let opacity = if cell.style.modifiers.dim {
                        " opacity=\"0.65\""
                    } else {
                        ""
                    };
                    let baseline = py + CELL_H - 4;
                    out.push_str(&format!(
                        "<text x=\"{px}\" y=\"{baseline}\" fill=\"{fg}\"{weight}{opacity}>{}</text>\n",
                        SvgEscape(&cell.symbol).escaped()
                    ));
                }
            }
        }
        out.push_str("</g>\n</svg>\n");
        out
    }
}

struct SvgColor(Color);

impl SvgColor {
    fn hex(self) -> Option<String> {
        match self.0 {
            Color::Reset => None,
            Color::Rgb(r, g, b) => Some(format!("#{r:02x}{g:02x}{b:02x}")),
            Color::Ansi(code) => Some(Self::ansi_hex(code).to_string()),
            Color::Indexed(code) => Some(Self::indexed_hex(code)),
        }
    }

    fn indexed_hex(code: u8) -> String {
        match code {
            0..=15 => Self::ansi_hex(code).to_string(),
            16..=231 => {
                let idx = code - 16;
                let levels = [0u8, 95, 135, 175, 215, 255];
                let r = levels[(idx / 36) as usize];
                let g = levels[((idx / 6) % 6) as usize];
                let b = levels[(idx % 6) as usize];
                format!("#{r:02x}{g:02x}{b:02x}")
            }
            232..=255 => {
                let gray = 8 + (code - 232) * 10;
                format!("#{gray:02x}{gray:02x}{gray:02x}")
            }
        }
    }

    fn ansi_hex(code: u8) -> &'static str {
        match code % 16 {
            0 => "#181825",
            1 | 9 => "#f38ba8",
            2 | 10 => "#a6e3a1",
            3 | 11 => "#f9e2af",
            4 | 12 => "#89b4fa",
            5 | 13 => "#cba6f7",
            6 | 14 => "#94e2d5",
            _ => "#cdd6f4",
        }
    }
}

struct SvgEscape<'a>(&'a str);

impl SvgEscape<'_> {
    fn escaped(self) -> String {
        let mut out = String::with_capacity(self.0.len());
        for ch in self.0.chars() {
            match ch {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&#39;"),
                ch if (ch as u32) < 0x20 && !matches!(ch, '\t' | '\n' | '\r') => {}
                other => out.push(other),
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::CellGridMut;
    use crate::style::{CellModifiers, CellStyle};

    #[test]
    fn renders_headless_cell_grid_to_valid_svg_with_colors_and_escaping() {
        let mut grid = CellGrid::new(24, 4);
        let style = CellStyle {
            fg: Color::Rgb(166, 227, 161),
            bg: Color::Rgb(49, 50, 68),
            modifiers: CellModifiers {
                bold: true,
                ..CellModifiers::default()
            },
        };
        for (i, ch) in "<vmux & tui>".chars().enumerate() {
            CellGridMut(&mut grid).set_cell(1 + i as u16, 1, &ch.to_string(), 1, style);
        }
        let svg = CellGridSvg(&grid).render("Vmux TUI");
        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>\n"));
        assert!(svg.contains("fill=\"#313244\""));
        assert!(svg.contains("fill=\"#a6e3a1\""));
        assert!(svg.contains("&lt;"));
        assert!(svg.contains("&amp;"));
        assert!(svg.contains("Vmux TUI"));
    }
}
