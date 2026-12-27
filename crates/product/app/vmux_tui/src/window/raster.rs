use std::collections::HashMap;

use bevy_ecs::prelude::*;
use bevy_window::prelude::*;
use serde::{Deserialize, Serialize};

use super::font::TuiMonoFont;
use crate::{Rgb, TuiCell, TuiGrid};

pub(super) const BASE_FONT_PT: f32 = 13.5;
const MAX_GLYPH_CACHE: usize = 4096;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct CachedGlyph {
    offset_x: i32,
    offset_y: i32,
    width: usize,
    height: usize,
    alpha: Vec<u8>,
}

impl CachedGlyph {
    fn get_or_load(atlas: &mut TuiGlyphAtlas, ch: char, font_size_px: f32) -> Option<&Self> {
        let size_bits = font_size_px.to_bits();
        let key = (ch, size_bits);
        if !atlas.cache.contains_key(&key) {
            if atlas.cache.len() >= MAX_GLYPH_CACHE {
                atlas.cache.retain(|&(_, bits), _| bits == size_bits);
                if atlas.cache.len() >= MAX_GLYPH_CACHE {
                    atlas.cache.clear();
                }
            }
            let (offset_x, offset_y, width, height, alpha) =
                atlas.font.outline(ch, font_size_px)?;
            atlas.cache.insert(
                key,
                Self {
                    offset_x,
                    offset_y,
                    width,
                    height,
                    alpha,
                },
            );
        }
        atlas.cache.get(&key)
    }

    fn blit(
        &self,
        buf: &mut [u8],
        width: usize,
        height: usize,
        origin_x: i32,
        origin_y: i32,
        fg: Rgb,
    ) {
        for gy in 0..self.height {
            let dy = origin_y + gy as i32;
            if dy < 0 || dy >= height as i32 {
                continue;
            }
            let row_off = dy as usize * width;
            let glyph_row = gy * self.width;
            for gx in 0..self.width {
                let dx = origin_x + gx as i32;
                if dx < 0 || dx >= width as i32 {
                    continue;
                }
                let a = u16::from(self.alpha[glyph_row + gx]);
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
    }
}

#[derive(Component)]
pub(super) struct TuiGlyphAtlas {
    pub(super) font: TuiMonoFont,
    pub(super) cache: HashMap<(char, u32), CachedGlyph>,
}

impl Default for TuiGlyphAtlas {
    fn default() -> Self {
        Self {
            font: TuiMonoFont::load_system(),
            cache: HashMap::new(),
        }
    }
}

#[derive(Component, Clone, Copy, Debug)]
pub(super) struct TuiCellMetrics {
    pub font_size_px: f32,
    pub cell_w: usize,
    pub cell_h: usize,
    pub baseline: i32,
}

impl TuiCellMetrics {
    pub(super) fn for_scale(atlas: &TuiGlyphAtlas, scale_factor: f32) -> Self {
        let scale = scale_factor.clamp(1.0, 4.0);
        let px = (BASE_FONT_PT * scale).round();
        let (cell_w, cell_h, baseline) = atlas.font.cell_metrics(scale, px);
        Self {
            font_size_px: px,
            cell_w,
            cell_h,
            baseline,
        }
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

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct TuiGridRenderer<'w, 's> {
    pub(super) atlas: Query<'w, 's, &'static mut TuiGlyphAtlas>,
    pub(super) windows: Query<
        'w,
        's,
        (
            Entity,
            &'static Window,
            &'static mut TuiCellMetrics,
            &'static mut TuiFramebuffer,
        ),
        With<super::TuiWindow>,
    >,
    pub(super) clock: Res<'w, vmux_ecs::time::Clock>,
    pub(super) commands: Commands<'w, 's>,
}

impl TuiGridRenderer<'_, '_> {
    pub(super) fn render(
        atlas: &mut TuiGlyphAtlas,
        metrics: &TuiCellMetrics,
        grid: &TuiGrid,
        width: usize,
        height: usize,
        buf: &mut Vec<u8>,
    ) {
        let needed = width.saturating_mul(height).saturating_mul(4);
        if buf.len() != needed {
            buf.resize(needed, 255);
        }
        let bg = grid.default_bg;
        for chunk in buf.chunks_exact_mut(4) {
            chunk.copy_from_slice(&[bg.0, bg.1, bg.2, 255]);
        }
        let canvas = PixelCanvas { width, height };
        let (cw, ch) = (metrics.cell_w, metrics.cell_h);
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
                let Some(cell) = grid.cell(col, row) else {
                    continue;
                };
                canvas.fill_rect(buf, px, py, cw, ch, cell.bg);
                if cell.wide_continuation || cell.ch == ' ' {
                    if cell.underline {
                        canvas.draw_underline(buf, px, py, cw, ch, cell.fg);
                    }
                    continue;
                }
                let fg = if cell.dim {
                    cell.bg.lift(cell.fg, 60)
                } else {
                    cell.fg
                };
                if !canvas.draw_box_glyph(buf, px, py, cw, ch, cell.ch, fg) {
                    Self::draw_text_glyph(atlas, metrics, buf, canvas, px, py, cell, fg);
                }
                if cell.underline {
                    canvas.draw_underline(buf, px, py, cw, ch, fg);
                }
            }
        }
        if let Some((ccol, crow)) = grid.cursor {
            let (px, py) = (usize::from(ccol) * cw, usize::from(crow) * ch);
            if px < width && py < height {
                canvas.fill_rect(buf, px, py, (cw / 4).max(2), ch, grid.default_fg);
            }
        }
    }

    fn draw_text_glyph(
        atlas: &mut TuiGlyphAtlas,
        metrics: &TuiCellMetrics,
        buf: &mut [u8],
        canvas: PixelCanvas,
        px: usize,
        py: usize,
        cell: &TuiCell,
        fg: Rgb,
    ) {
        let Some(glyph) = CachedGlyph::get_or_load(atlas, cell.ch, metrics.font_size_px) else {
            return;
        };
        let origin_x = px as i32 + glyph.offset_x;
        let origin_y = py as i32 + metrics.baseline + glyph.offset_y;
        glyph.blit(buf, canvas.width, canvas.height, origin_x, origin_y, fg);
        if cell.bold {
            glyph.blit(buf, canvas.width, canvas.height, origin_x + 1, origin_y, fg);
        }
    }
}

#[derive(Clone, Copy)]
struct PixelCanvas {
    width: usize,
    height: usize,
}

impl PixelCanvas {
    fn draw_box_glyph(
        self,
        buf: &mut [u8],
        px: usize,
        py: usize,
        cw: usize,
        ch: usize,
        glyph: char,
        fg: Rgb,
    ) -> bool {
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
                self.fill_rect(buf, px, py, (cw / 3).max(2), ch, fg);
                return true;
            }
            '█' => {
                self.fill_rect(buf, px, py, cw, ch, fg);
                return true;
            }
            '▀' => {
                self.fill_rect(buf, px, py, cw, ch / 2, fg);
                return true;
            }
            '▄' => {
                self.fill_rect(buf, px, cy, cw, py + ch - cy, fg);
                return true;
            }
            _ => return false,
        };
        if left {
            self.fill_rect(buf, px, cy, left_w, stroke, fg);
        }
        if right {
            self.fill_rect(buf, cx, cy, right_w, stroke, fg);
        }
        if up {
            self.fill_rect(buf, cx, py, stroke, top_h, fg);
        }
        if down {
            self.fill_rect(buf, cx, cy, stroke, bot_h, fg);
        }
        true
    }

    fn draw_underline(self, buf: &mut [u8], px: usize, py: usize, cw: usize, ch: usize, fg: Rgb) {
        let thickness = (ch / 14).max(1);
        let y = py + ch.saturating_sub(thickness + 1);
        self.fill_rect(buf, px, y, cw, thickness, fg);
    }

    fn fill_rect(self, buf: &mut [u8], x: usize, y: usize, w: usize, h: usize, rgb: Rgb) {
        let x_end = (x + w).min(self.width);
        let y_end = (y + h).min(self.height);
        for row in y..y_end {
            let row_off = row * self.width;
            for col in x..x_end {
                let idx = (row_off + col) * 4;
                buf[idx] = rgb.0;
                buf[idx + 1] = rgb.1;
                buf[idx + 2] = rgb.2;
                buf[idx + 3] = 255;
            }
        }
    }
}
