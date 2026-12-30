use std::fmt::Write as _;

use crate::tui::grid::{CellGrid, GridLayout};
use crate::tui::style::Color;

const CELL_W: u32 = 9;
const CELL_H: u32 = 18;
const PAD_X: u32 = 16;
const PAD_Y: u32 = 14;
const TITLEBAR_H: u32 = 34;

const ANSI_COLORS: [&str; 16] = [
    "#181825", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#cba6f7", "#94e2d5", "#cdd6f4",
    "#cdd6f4", "#f38ba8", "#a6e3a1", "#f9e2af", "#89b4fa", "#cba6f7", "#94e2d5", "#cdd6f4",
];
const CUBE_LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];

pub struct CellGridSvg<'a> {
    pub grid: &'a CellGrid,
    pub title: &'a str,
}

impl From<CellGridSvg<'_>> for String {
    fn from(svg: CellGridSvg<'_>) -> Self {
        let (cols, rows) = (u32::from(svg.grid.cols), u32::from(svg.grid.rows));
        let (canvas_w, canvas_h) = (
            cols * CELL_W + PAD_X * 2,
            rows * CELL_H + PAD_Y * 2 + TITLEBAR_H,
        );
        let write_escaped = |out: &mut String, text: &str| {
            for ch in text.chars() {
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
        };
        let write_color = |out: &mut String, color: Color| match color {
            Color::Reset => out.push_str("#cdd6f4"),
            Color::Rgb(r, g, b) => {
                let _ = write!(out, "#{r:02x}{g:02x}{b:02x}");
            }
            Color::Ansi(code) | Color::Indexed(code @ 0..=15) => {
                out.push_str(ANSI_COLORS[(code % 16) as usize]);
            }
            Color::Indexed(code @ 16..=231) => {
                let (i, l) = ((code - 16) as usize, CUBE_LEVELS);
                let _ = write!(
                    out,
                    "#{:02x}{:02x}{:02x}",
                    l[i / 36],
                    l[(i / 6) % 6],
                    l[i % 6]
                );
            }
            Color::Indexed(code) => {
                let g = 8 + (code - 232) * 10;
                let _ = write!(out, "#{g:02x}{g:02x}{g:02x}");
            }
        };
        let mut out = String::with_capacity((cols * rows * 24) as usize);
        let mid_x = canvas_w / 2;
        let _ = write!(
            out,
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{canvas_w}\" height=\"{canvas_h}\" viewBox=\"0 0 {canvas_w} {canvas_h}\">\n\
             <rect x=\"0\" y=\"0\" width=\"{canvas_w}\" height=\"{canvas_h}\" rx=\"12\" fill=\"#1e1e2e\" stroke=\"#45475a\" stroke-width=\"1\"/>\n\
             <circle cx=\"20\" cy=\"17\" r=\"5.5\" fill=\"#f38ba8\"/>\n\
             <circle cx=\"38\" cy=\"17\" r=\"5.5\" fill=\"#f9e2af\"/>\n\
             <circle cx=\"56\" cy=\"17\" r=\"5.5\" fill=\"#a6e3a1\"/>\n\
             <text x=\"{mid_x}\" y=\"21\" text-anchor=\"middle\" font-family=\"ui-monospace,SFMono-Regular,Menlo,monospace\" font-size=\"12\" fill=\"#a6adc8\">"
        );
        write_escaped(&mut out, svg.title);
        out.push_str("</text>\n<g font-family=\"ui-monospace,SFMono-Regular,Menlo,monospace\" font-size=\"13\">\n");
        let layout = GridLayout::for_grid(svg.grid);
        for y in 0..svg.grid.rows {
            let py = TITLEBAR_H + PAD_Y + u32::from(y) * CELL_H;
            for x in 0..svg.grid.cols {
                let Some(cell) = layout.cell(svg.grid, x, y).filter(|c| !c.continuation) else {
                    continue;
                };
                let (px, w) = (
                    PAD_X + u32::from(x) * CELL_W,
                    u32::from(cell.width.max(1)) * CELL_W,
                );
                if cell.style.bg != Color::Reset {
                    let _ = write!(
                        out,
                        "<rect x=\"{px}\" y=\"{py}\" width=\"{w}\" height=\"{CELL_H}\" fill=\""
                    );
                    write_color(&mut out, cell.style.bg);
                    out.push_str("\"/>\n");
                }
                if !cell.symbol.is_empty() && cell.symbol != " " {
                    let m = cell.style.modifiers;
                    let weight = if m.bold { " font-weight=\"700\"" } else { "" };
                    let opacity = if m.dim { " opacity=\"0.65\"" } else { "" };
                    let baseline = py + CELL_H - 4;
                    let _ = write!(out, "<text x=\"{px}\" y=\"{baseline}\" fill=\"");
                    write_color(&mut out, cell.style.fg);
                    let _ = write!(out, "\"{weight}{opacity}>");
                    write_escaped(&mut out, &cell.symbol);
                    out.push_str("</text>\n");
                }
            }
        }
        out.push_str("</g>\n</svg>\n");
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tui::grid::GridLayout;
    use crate::tui::style::{CellModifiers, CellStyle};

    #[test]
    fn renders_headless_cell_grid_to_valid_svg_with_colors_and_escaping() {
        let mut grid = CellGrid::from((24, 4));
        let style = CellStyle {
            fg: Color::Rgb(166, 227, 161),
            bg: Color::Rgb(49, 50, 68),
            modifiers: CellModifiers {
                bold: true,
                ..CellModifiers::default()
            },
        };
        for (i, ch) in "<vmux & tui>".chars().enumerate() {
            GridLayout::for_grid(&grid).write_cell(
                &mut grid,
                1 + i as u16,
                1,
                &ch.to_string(),
                1,
                style,
            );
        }
        let svg = String::from(CellGridSvg {
            grid: &grid,
            title: "Vmux TUI",
        });
        assert!(svg.starts_with("<svg "));
        assert!(svg.ends_with("</svg>\n"));
        assert!(svg.contains("fill=\"#313244\""));
        assert!(svg.contains("fill=\"#a6e3a1\""));
        assert!(svg.contains("&lt;"));
        assert!(svg.contains("&amp;"));
        assert!(svg.contains("Vmux TUI"));
    }
}
