use std::collections::HashMap;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use super::font::TuiMonoFont;
use crate::{Rgb, TuiGrid};

pub(super) const BASE_FONT_PT: f32 = 13.5;
const MAX_GLYPH_CACHE: usize = 4096;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct CachedGlyph {
    pub(super) offset_x: i32,
    pub(super) offset_y: i32,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) alpha: Vec<u8>,
}

struct GlyphCacheEntry<'a>(Option<&'a CachedGlyph>);

impl<'a> From<(&'a mut TuiGlyphAtlas, char, f32)> for GlyphCacheEntry<'a> {
    fn from((atlas, ch, font_size_px): (&'a mut TuiGlyphAtlas, char, f32)) -> Self {
        let size_bits = font_size_px.to_bits();
        let key = (ch, size_bits);
        if !atlas.cache.contains_key(&key) {
            if atlas.cache.len() >= MAX_GLYPH_CACHE {
                atlas.cache.retain(|&(_, bits), _| bits == size_bits);
                if atlas.cache.len() >= MAX_GLYPH_CACHE {
                    atlas.cache.clear();
                }
            }
            if let Ok(loaded) = CachedGlyph::try_from((&atlas.font, ch, font_size_px)) {
                atlas.cache.insert(key, loaded);
            }
        }
        Self(atlas.cache.get(&key))
    }
}

struct GlyphBlit;

impl From<(&CachedGlyph, PixelCanvas, &mut [u8], i32, i32, Rgb)> for GlyphBlit {
    fn from(
        (glyph, canvas, buf, origin_x, origin_y, fg): (
            &CachedGlyph,
            PixelCanvas,
            &mut [u8],
            i32,
            i32,
            Rgb,
        ),
    ) -> Self {
        let (width, height) = (canvas.width, canvas.height);
        for gy in 0..glyph.height {
            let dy = origin_y + gy as i32;
            if dy < 0 || dy >= height as i32 {
                continue;
            }
            let row_off = dy as usize * width;
            let glyph_row = gy * glyph.width;
            for gx in 0..glyph.width {
                let dx = origin_x + gx as i32;
                if dx < 0 || dx >= width as i32 {
                    continue;
                }
                let a = u16::from(glyph.alpha[glyph_row + gx]);
                if a == 0 {
                    continue;
                }
                let idx = (row_off + dx as usize) * 4;
                if a == 255 {
                    buf[idx] = fg.0;
                    buf[idx + 1] = fg.1;
                    buf[idx + 2] = fg.2;
                } else {
                    let inv = 255 - a;
                    buf[idx] = ((u16::from(fg.0) * a + u16::from(buf[idx]) * inv) / 255) as u8;
                    buf[idx + 1] =
                        ((u16::from(fg.1) * a + u16::from(buf[idx + 1]) * inv) / 255) as u8;
                    buf[idx + 2] =
                        ((u16::from(fg.2) * a + u16::from(buf[idx + 2]) * inv) / 255) as u8;
                }
            }
        }
        Self
    }
}

#[derive(Component, Default)]
pub(super) struct TuiGlyphAtlas {
    pub(super) font: TuiMonoFont,
    pub(super) cache: HashMap<(char, u32), CachedGlyph>,
}

#[derive(Component, Clone, Copy, Debug)]
pub(super) struct TuiCellMetrics {
    pub font_size_px: f32,
    pub cell_w: usize,
    pub cell_h: usize,
    pub baseline: i32,
}

impl From<(&TuiGlyphAtlas, f32)> for TuiCellMetrics {
    fn from((atlas, scale_factor): (&TuiGlyphAtlas, f32)) -> Self {
        Self::from((&atlas.font, scale_factor))
    }
}

#[derive(Clone, Copy)]
pub(super) struct TuiGridDims(pub(super) u16, pub(super) u16);

impl From<(&TuiCellMetrics, u32, u32)> for TuiGridDims {
    fn from((metrics, phys_w, phys_h): (&TuiCellMetrics, u32, u32)) -> Self {
        let cols = (phys_w as usize / metrics.cell_w.max(1)).clamp(20, 400) as u16;
        let rows = (phys_h as usize / metrics.cell_h.max(1)).clamp(6, 200) as u16;
        Self(cols, rows)
    }
}

#[derive(Component, Default)]
pub(super) struct TuiFramebuffer {
    pub pixels: Vec<u8>,
    pub presented_size: (u32, u32),
    pub needs_present: bool,
}

pub(super) struct GridRasterInput<'a> {
    pub(super) atlas: &'a mut TuiGlyphAtlas,
    pub(super) metrics: &'a TuiCellMetrics,
    pub(super) grid: &'a TuiGrid,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) buf: &'a mut Vec<u8>,
}

pub(super) struct RasterizedGrid;

impl From<GridRasterInput<'_>> for RasterizedGrid {
    fn from(input: GridRasterInput<'_>) -> Self {
        let GridRasterInput {
            atlas,
            metrics,
            grid,
            width,
            height,
            buf,
        } = input;
        let needed = width.saturating_mul(height).saturating_mul(4);
        if buf.len() != needed {
            buf.resize(needed, 255);
        }
        let bg = grid.default_bg;
        for chunk in buf.chunks_exact_mut(4) {
            chunk.copy_from_slice(&[bg.0, bg.1, bg.2, 255]);
        }
        let canvas = PixelCanvas { width, height };
        let buf = buf.as_mut_slice();
        let (cw, ch) = (metrics.cell_w, metrics.cell_h);
        let underline_h = (ch / 14).max(1);
        let underline_off = ch.saturating_sub(underline_h + 1);
        let cols = usize::from(grid.cols);
        for row in 0..grid.rows {
            let py = usize::from(row) * ch;
            if py >= height {
                break;
            }
            for col in 0..grid.cols {
                let px = usize::from(col) * cw;
                if px >= width {
                    break;
                }
                let Some(cell) = grid.cells.get(usize::from(row) * cols + usize::from(col)) else {
                    continue;
                };
                let _ = PixelRectFill::from((canvas, &mut *buf, [px, py, cw, ch], cell.bg));
                if cell.wide_continuation || cell.ch == ' ' {
                    if cell.underline {
                        let rect = [px, py + underline_off, cw, underline_h];
                        let _ = PixelRectFill::from((canvas, &mut *buf, rect, cell.fg));
                    }
                    continue;
                }
                let fg = if cell.dim {
                    Rgb::from((cell.bg, cell.fg, 60, 100))
                } else {
                    cell.fg
                };
                if !BoxGlyphDraw::from((canvas, &mut *buf, [px, py, cw, ch], cell.ch, fg)).0
                    && let Some(glyph) =
                        GlyphCacheEntry::from((&mut *atlas, cell.ch, metrics.font_size_px)).0
                {
                    let ox = px as i32 + glyph.offset_x;
                    let oy = py as i32 + metrics.baseline + glyph.offset_y;
                    let _ = GlyphBlit::from((glyph, canvas, &mut *buf, ox, oy, fg));
                    if cell.bold {
                        let _ = GlyphBlit::from((glyph, canvas, &mut *buf, ox + 1, oy, fg));
                    }
                }
                if cell.underline {
                    let rect = [px, py + underline_off, cw, underline_h];
                    let _ = PixelRectFill::from((canvas, &mut *buf, rect, fg));
                }
            }
        }
        if let Some((ccol, crow)) = grid.cursor {
            let (px, py) = (usize::from(ccol) * cw, usize::from(crow) * ch);
            if px < width && py < height {
                let rect = [px, py, (cw / 4).max(2), ch];
                let _ = PixelRectFill::from((canvas, &mut *buf, rect, grid.default_fg));
            }
        }
        Self
    }
}

#[derive(Clone, Copy)]
struct PixelCanvas {
    width: usize,
    height: usize,
}

#[derive(Clone, Copy)]
struct BoxGlyphDraw(bool);

impl From<(PixelCanvas, &mut [u8], [usize; 4], char, Rgb)> for BoxGlyphDraw {
    fn from(
        (canvas, buf, [px, py, cw, ch], glyph, fg): (PixelCanvas, &mut [u8], [usize; 4], char, Rgb),
    ) -> Self {
        let stroke = (cw / 7).max(1);
        let cx = px + cw / 2;
        let cy = py + ch / 2;
        let left_w = cx - px + stroke;
        let right_w = px + cw - cx;
        let top_h = cy - py + stroke;
        let bot_h = py + ch - cy;
        let (up, down, left, right) = match glyph {
            '─' | '━' => (false, false, true, true),
            '│' | '┃' => (true, true, false, false),
            '┌' | '╭' => (false, true, false, true),
            '┐' | '╮' => (false, true, true, false),
            '└' | '╰' => (true, false, false, true),
            '┘' | '╯' => (true, false, true, false),
            '├' => (true, true, false, true),
            '┤' => (true, true, true, false),
            '┬' => (false, true, true, true),
            '┴' => (true, false, true, true),
            '┼' => (true, true, true, true),
            '▍' | '▎' | '▏' => {
                let _ = PixelRectFill::from((canvas, buf, [px, py, (cw / 3).max(2), ch], fg));
                return Self(true);
            }
            '█' => {
                let _ = PixelRectFill::from((canvas, buf, [px, py, cw, ch], fg));
                return Self(true);
            }
            '▀' => {
                let _ = PixelRectFill::from((canvas, buf, [px, py, cw, ch / 2], fg));
                return Self(true);
            }
            '▄' => {
                let _ = PixelRectFill::from((canvas, buf, [px, cy, cw, py + ch - cy], fg));
                return Self(true);
            }
            _ => return Self(false),
        };
        if left {
            let _ = PixelRectFill::from((canvas, &mut *buf, [px, cy, left_w, stroke], fg));
        }
        if right {
            let _ = PixelRectFill::from((canvas, &mut *buf, [cx, cy, right_w, stroke], fg));
        }
        if up {
            let _ = PixelRectFill::from((canvas, &mut *buf, [cx, py, stroke, top_h], fg));
        }
        if down {
            let _ = PixelRectFill::from((canvas, &mut *buf, [cx, cy, stroke, bot_h], fg));
        }
        Self(true)
    }
}

struct PixelRectFill;

impl From<(PixelCanvas, &mut [u8], [usize; 4], Rgb)> for PixelRectFill {
    fn from((canvas, buf, [x, y, w, h], rgb): (PixelCanvas, &mut [u8], [usize; 4], Rgb)) -> Self {
        let x_end = (x + w).min(canvas.width);
        let y_end = (y + h).min(canvas.height);
        for row in y..y_end {
            let row_off = row * canvas.width;
            for col in x..x_end {
                let idx = (row_off + col) * 4;
                buf[idx] = rgb.0;
                buf[idx + 1] = rgb.1;
                buf[idx + 2] = rgb.2;
                buf[idx + 3] = 255;
            }
        }
        Self
    }
}
