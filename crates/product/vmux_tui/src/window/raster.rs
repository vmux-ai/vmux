use std::collections::HashMap;

use bevy::prelude::*;
use serde::{Deserialize, Serialize};

use crate::driver::tui_raster::TuiMonoFont;
use crate::{Rgb, TuiCell, TuiGrid};

const BASE_FONT_PT: f32 = 13.5;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct CachedGlyph {
    offset_x: i32,
    offset_y: i32,
    width: usize,
    height: usize,
    alpha: Vec<u8>,
}

impl CachedGlyph {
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

#[derive(Resource)]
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

pub(super) struct TuiGlyphAtlasOps<'a>(pub(super) &'a TuiGlyphAtlas);

impl TuiGlyphAtlasOps<'_> {
    pub(super) fn measure(self, scale: f32, px: f32) -> (usize, usize, i32) {
        self.0.font.cell_metrics(scale, px)
    }
}

pub(super) struct TuiGlyphAtlasMut<'a>(pub(super) &'a mut TuiGlyphAtlas);

impl TuiGlyphAtlasMut<'_> {
    const MAX_GLYPH_CACHE: usize = 4096;

    fn glyph(&mut self, ch: char, font_size_px: f32) -> Option<&CachedGlyph> {
        let size_bits = font_size_px.to_bits();
        let key = (ch, size_bits);
        if !self.0.cache.contains_key(&key) {
            if self.0.cache.len() >= Self::MAX_GLYPH_CACHE {
                self.0.cache.retain(|&(_, bits), _| bits == size_bits);
                if self.0.cache.len() >= Self::MAX_GLYPH_CACHE {
                    self.0.cache.clear();
                }
            }
            let (offset_x, offset_y, width, height, alpha) =
                self.0.font.outline(ch, font_size_px)?;
            self.0.cache.insert(
                key,
                CachedGlyph {
                    offset_x,
                    offset_y,
                    width,
                    height,
                    alpha,
                },
            );
        }
        self.0.cache.get(&key)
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
        let mut metrics = Self {
            font_size_px: 0.0,
            cell_w: 8,
            cell_h: 16,
            baseline: 12,
        };
        TuiCellMetricsMut(&mut metrics).sync_scale(atlas, scale_factor);
        metrics
    }
}

pub(super) struct TuiCellMetricsMut<'a>(pub(super) &'a mut TuiCellMetrics);

impl TuiCellMetricsMut<'_> {
    pub(super) fn sync_scale(&mut self, atlas: &TuiGlyphAtlas, scale_factor: f32) {
        let scale = scale_factor.clamp(1.0, 4.0);
        let px = (BASE_FONT_PT * scale).round();
        if (self.0.font_size_px - px).abs() < 0.25 {
            return;
        }
        self.0.font_size_px = px;
        let (cell_w, cell_h, baseline) = TuiGlyphAtlasOps(atlas).measure(scale, px);
        self.0.cell_w = cell_w;
        self.0.cell_h = cell_h;
        self.0.baseline = baseline;
    }
}

pub(super) struct TuiCellMetricsOps<'a>(pub(super) &'a TuiCellMetrics);

impl TuiCellMetricsOps<'_> {
    pub(super) fn cell_size(self) -> (usize, usize) {
        (self.0.cell_w.max(1), self.0.cell_h.max(1))
    }

    pub(super) fn grid_dims(self, phys_w: u32, phys_h: u32) -> (u16, u16) {
        let cols = (phys_w as usize / self.0.cell_w.max(1)).clamp(20, 400) as u16;
        let rows = (phys_h as usize / self.0.cell_h.max(1)).clamp(6, 200) as u16;
        (cols, rows)
    }
}

#[derive(Component, Default)]
pub(super) struct TuiFramebuffer {
    pub pixels: Vec<u8>,
    pub presented_size: (u32, u32),
    pub needs_present: bool,
}

#[derive(bevy::ecs::system::SystemParam)]
pub(super) struct TuiGridRenderer<'w> {
    pub(super) atlas: ResMut<'w, TuiGlyphAtlas>,
}

impl TuiGridRenderer<'_> {
    pub(super) fn render(
        &mut self,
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
            chunk[0] = bg.0;
            chunk[1] = bg.1;
            chunk[2] = bg.2;
            chunk[3] = 255;
        }
        let canvas = PixelCanvas { width, height };
        let cw = metrics.cell_w;
        let ch = metrics.cell_h;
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
                    self.draw_text_glyph(metrics, buf, canvas, px, py, cell, fg);
                }
                if cell.underline {
                    canvas.draw_underline(buf, px, py, cw, ch, fg);
                }
            }
        }
        if let Some((ccol, crow)) = grid.cursor {
            let px = usize::from(ccol) * cw;
            let py = usize::from(crow) * ch;
            if px < width && py < height {
                let cursor_w = (cw / 4).max(2);
                canvas.fill_rect(buf, px, py, cursor_w, ch, grid.default_fg);
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_text_glyph(
        &mut self,
        metrics: &TuiCellMetrics,
        buf: &mut [u8],
        canvas: PixelCanvas,
        px: usize,
        py: usize,
        cell: &TuiCell,
        fg: Rgb,
    ) {
        let mut atlas = TuiGlyphAtlasMut(&mut self.atlas);
        let Some(glyph) = atlas.glyph(cell.ch, metrics.font_size_px) else {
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
    #[allow(clippy::too_many_arguments)]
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
