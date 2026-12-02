#[cfg(all(target_os = "macos", feature = "native-glass"))]
use core::ffi::c_void;
use std::collections::HashMap;
use std::fs;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
#[cfg(all(target_os = "macos", feature = "native-glass"))]
use objc2::runtime::AnyObject;
#[cfg(all(target_os = "macos", feature = "native-glass"))]
use objc2_app_kit::{NSColor, NSView};
#[cfg(all(target_os = "macos", feature = "native-glass"))]
use objc2_core_graphics::{
    CGBitmapContextCreate, CGBitmapContextCreateImage, CGColorSpace, CGImageAlphaInfo,
};
#[cfg(all(target_os = "macos", feature = "native-glass"))]
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use vmux_tui::{Rgb, TuiCell, TuiGrid};

struct CachedGlyph {
    offset_x: i32,
    offset_y: i32,
    width: usize,
    height: usize,
    alpha: Vec<u8>,
}

pub(crate) struct TuiRasterizer {
    font: Option<FontVec>,
    font_size_px: f32,
    cell_w: usize,
    cell_h: usize,
    baseline: i32,
    cache: HashMap<(char, u32), CachedGlyph>,
}

impl TuiRasterizer {
    const BASE_FONT_PT: f32 = 13.5;

    pub(crate) fn new(scale_factor: f32) -> Self {
        let font = Self::load_system_mono_font();
        let mut raster = Self {
            font,
            font_size_px: 0.0,
            cell_w: 8,
            cell_h: 16,
            baseline: 12,
            cache: HashMap::new(),
        };
        raster.set_scale(scale_factor);
        raster
    }

    pub(crate) fn set_scale(&mut self, scale_factor: f32) {
        let scale = scale_factor.clamp(1.0, 4.0);
        let px = (Self::BASE_FONT_PT * scale).round();
        if (self.font_size_px - px).abs() < 0.25 {
            return;
        }
        self.font_size_px = px;
        self.cache.clear();
        if let Some(font) = &self.font {
            let scaled = font.as_scaled(PxScale::from(px));
            let advance = scaled.h_advance(font.glyph_id('M')).ceil().max(6.0);
            let ascent = scaled.ascent().ceil();
            let descent = scaled.descent().abs().ceil();
            let line_gap = (px * 0.22).ceil();
            self.cell_w = advance as usize;
            self.cell_h = (ascent + descent + line_gap).max(px + 2.0) as usize;
            self.baseline = (ascent + line_gap * 0.5).round() as i32;
        } else {
            self.cell_w = (8.0 * scale).round() as usize;
            self.cell_h = (16.0 * scale).round() as usize;
            self.baseline = (12.0 * scale).round() as i32;
        }
    }

    pub(crate) fn cell_size(&self) -> (usize, usize) {
        (self.cell_w.max(1), self.cell_h.max(1))
    }

    pub(crate) fn grid_dims(&self, phys_w: u32, phys_h: u32) -> (u16, u16) {
        let cols = (phys_w as usize / self.cell_w.max(1)).clamp(20, 400) as u16;
        let rows = (phys_h as usize / self.cell_h.max(1)).clamp(6, 200) as u16;
        (cols, rows)
    }

    pub(crate) fn render_into(
        &mut self,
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
        let cw = self.cell_w;
        let ch = self.cell_h;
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
                Self::fill_rect(buf, width, height, px, py, cw, ch, cell.bg);
                if cell.wide_continuation || cell.ch == ' ' {
                    if cell.underline {
                        Self::draw_underline(buf, width, height, px, py, cw, ch, cell.fg);
                    }
                    continue;
                }
                let fg = if cell.dim {
                    cell.bg.lift(cell.fg, 60)
                } else {
                    cell.fg
                };
                if !Self::draw_box_glyph(buf, width, height, px, py, cw, ch, cell.ch, fg) {
                    self.draw_text_glyph(buf, width, height, px, py, cell, fg);
                }
                if cell.underline {
                    Self::draw_underline(buf, width, height, px, py, cw, ch, fg);
                }
            }
        }
        if let Some((ccol, crow)) = grid.cursor {
            let px = usize::from(ccol) * cw;
            let py = usize::from(crow) * ch;
            if px < width && py < height {
                let cursor_w = (cw / 4).max(2);
                Self::fill_rect(buf, width, height, px, py, cursor_w, ch, grid.default_fg);
            }
        }
    }

    fn draw_text_glyph(
        &mut self,
        buf: &mut [u8],
        width: usize,
        height: usize,
        px: usize,
        py: usize,
        cell: &TuiCell,
        fg: Rgb,
    ) {
        let key = (cell.ch, self.font_size_px.to_bits());
        if !self.cache.contains_key(&key) {
            let Some(glyph) = self.rasterize(cell.ch) else {
                return;
            };
            self.cache.insert(key, glyph);
        }
        let Some(glyph) = self.cache.get(&key) else {
            return;
        };
        let origin_x = px as i32 + glyph.offset_x;
        let origin_y = py as i32 + self.baseline + glyph.offset_y;
        Self::blit_alpha(buf, width, height, origin_x, origin_y, glyph, fg);
        if cell.bold {
            Self::blit_alpha(buf, width, height, origin_x + 1, origin_y, glyph, fg);
        }
    }

    fn rasterize(&self, ch: char) -> Option<CachedGlyph> {
        let font = self.font.as_ref()?;
        let glyph_id = font.glyph_id(ch);
        let glyph = glyph_id.with_scale(PxScale::from(self.font_size_px));
        let outlined = font.outline_glyph(glyph)?;
        let bounds = outlined.px_bounds();
        let w = (bounds.width().ceil() as usize).max(1);
        let h = (bounds.height().ceil() as usize).max(1);
        let mut alpha = vec![0u8; w * h];
        outlined.draw(|x, y, cov| {
            let ux = x as usize;
            let uy = y as usize;
            if ux < w && uy < h {
                alpha[uy * w + ux] = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        Some(CachedGlyph {
            offset_x: bounds.min.x.round() as i32,
            offset_y: bounds.min.y.round() as i32,
            width: w,
            height: h,
            alpha,
        })
    }

    fn blit_alpha(
        buf: &mut [u8],
        width: usize,
        height: usize,
        origin_x: i32,
        origin_y: i32,
        glyph: &CachedGlyph,
        fg: Rgb,
    ) {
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
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_box_glyph(
        buf: &mut [u8],
        width: usize,
        height: usize,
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
                let bar_w = (cw / 3).max(2);
                Self::fill_rect(buf, width, height, px, py, bar_w, ch, fg);
                return true;
            }
            '█' => {
                Self::fill_rect(buf, width, height, px, py, cw, ch, fg);
                return true;
            }
            '▀' => {
                Self::fill_rect(buf, width, height, px, py, cw, ch / 2, fg);
                return true;
            }
            '▄' => {
                Self::fill_rect(buf, width, height, px, cy, cw, py + ch - cy, fg);
                return true;
            }
            _ => return false,
        };
        if left {
            Self::fill_rect(buf, width, height, px, cy, left_w, stroke, fg);
        }
        if right {
            Self::fill_rect(buf, width, height, cx, cy, right_w, stroke, fg);
        }
        if up {
            Self::fill_rect(buf, width, height, cx, py, stroke, top_h, fg);
        }
        if down {
            Self::fill_rect(buf, width, height, cx, cy, stroke, bot_h, fg);
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_underline(
        buf: &mut [u8],
        width: usize,
        height: usize,
        px: usize,
        py: usize,
        cw: usize,
        ch: usize,
        fg: Rgb,
    ) {
        let thickness = (ch / 14).max(1);
        let y = py + ch.saturating_sub(thickness + 1);
        Self::fill_rect(buf, width, height, px, y, cw, thickness, fg);
    }

    #[allow(clippy::too_many_arguments)]
    fn fill_rect(
        buf: &mut [u8],
        width: usize,
        height: usize,
        x: usize,
        y: usize,
        w: usize,
        h: usize,
        rgb: Rgb,
    ) {
        let x_end = (x + w).min(width);
        let y_end = (y + h).min(height);
        for row in y..y_end {
            let row_off = row * width;
            for col in x..x_end {
                let idx = (row_off + col) * 4;
                buf[idx] = rgb.0;
                buf[idx + 1] = rgb.1;
                buf[idx + 2] = rgb.2;
                buf[idx + 3] = 255;
            }
        }
    }

    fn load_system_mono_font() -> Option<FontVec> {
        const CANDIDATES: &[&str] = &[
            "/System/Library/Fonts/SFNSMono.ttf",
            "/System/Library/Fonts/Monaco.ttf",
            "/Library/Fonts/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        ];
        for path in CANDIDATES {
            if let Ok(bytes) = fs::read(path)
                && let Ok(font) = FontVec::try_from_vec(bytes)
            {
                return Some(font);
            }
        }
        None
    }

    #[cfg(all(target_os = "macos", feature = "native-glass"))]
    pub(crate) fn present_to_window(
        entity: bevy::prelude::Entity,
        width: usize,
        height: usize,
        scale: f64,
        bg: Rgb,
        pixels: &mut [u8],
    ) -> bool {
        if width == 0 || height == 0 || pixels.len() < width * height * 4 {
            return false;
        }
        let ns_view = bevy::winit::WINIT_WINDOWS.with_borrow(|windows| {
            let id = windows.entity_to_winit.get(&entity)?;
            let wrapper = windows.windows.get(id)?;
            let handle = wrapper.window_handle().ok()?;
            match handle.as_raw() {
                RawWindowHandle::AppKit(h) => Some(h.ns_view.as_ptr()),
                _ => None,
            }
        });
        let Some(ns_view) = ns_view else {
            return false;
        };
        let Some(color_space) = CGColorSpace::new_device_rgb() else {
            return false;
        };
        let Some(ctx) = (unsafe {
            CGBitmapContextCreate(
                pixels.as_mut_ptr().cast::<c_void>(),
                width,
                height,
                8,
                width * 4,
                Some(&color_space),
                CGImageAlphaInfo::PremultipliedLast.0,
            )
        }) else {
            return false;
        };
        let Some(image) = CGBitmapContextCreateImage(Some(&ctx)) else {
            return false;
        };
        let content: &NSView = unsafe { &*ns_view.cast::<NSView>() };
        content.setWantsLayer(true);
        let Some(layer) = content.layer() else {
            return false;
        };
        let bg_color = NSColor::colorWithSRGBRed_green_blue_alpha(
            f64::from(bg.0) / 255.0,
            f64::from(bg.1) / 255.0,
            f64::from(bg.2) / 255.0,
            1.0,
        );
        layer.setOpaque(true);
        layer.setContentsScale(scale);
        layer.setBackgroundColor(Some(&bg_color.CGColor()));
        let image_ref: &AnyObject = unsafe {
            &*(objc2_core_foundation::CFRetained::as_ptr(&image)
                .as_ptr()
                .cast::<AnyObject>())
        };
        unsafe {
            layer.setContents(Some(image_ref));
        }
        if let Some(window) = content.window() {
            window.setOpaque(true);
            window.setBackgroundColor(Some(&bg_color));
        }
        true
    }

    #[cfg(not(all(target_os = "macos", feature = "native-glass")))]
    pub(crate) fn present_to_window(
        _entity: bevy::prelude::Entity,
        _width: usize,
        _height: usize,
        _scale: f64,
        _bg: Rgb,
        _pixels: &mut [u8],
    ) -> bool {
        true
    }
}
