use std::path::Path;

use ab_glyph::{Font, FontVec, PxScale, ScaleFont};
use vmux_path::BoundedSymlink;

use super::raster::{BASE_FONT_PT, CachedGlyph, TuiCellMetrics};

const MAX_FONT_BYTES: u64 = 32 * 1024 * 1024;

pub(super) struct TuiMonoFont(Option<FontVec>);

impl Default for TuiMonoFont {
    fn default() -> Self {
        const CANDIDATES: &[&str] = &[
            "/System/Library/Fonts/SFNSMono.ttf",
            "/System/Library/Fonts/Monaco.ttf",
            "/Library/Fonts/JetBrainsMono-Regular.ttf",
            "/usr/share/fonts/truetype/dejavu/DejaVuSansMono.ttf",
            "/usr/share/fonts/truetype/liberation/LiberationMono-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSansMono.ttf",
        ];
        for path in CANDIDATES {
            if let Ok(bytes) = Vec::<u8>::try_from(BoundedSymlink(Path::new(path), MAX_FONT_BYTES))
                && let Ok(font) = FontVec::try_from_vec(bytes)
            {
                return Self(Some(font));
            }
        }
        Self(None)
    }
}

impl From<(&TuiMonoFont, f32)> for TuiCellMetrics {
    fn from((mono, scale_factor): (&TuiMonoFont, f32)) -> Self {
        let scale = scale_factor.clamp(1.0, 4.0);
        let px = (BASE_FONT_PT * scale).round();
        let (cell_w, cell_h, baseline) = if let Some(font) = &mono.0 {
            let scaled = font.as_scaled(PxScale::from(px));
            let advance = scaled.h_advance(font.glyph_id('M')).ceil().max(6.0);
            let ascent = scaled.ascent().ceil();
            let descent = scaled.descent().abs().ceil();
            let line_gap = (px * 0.22).ceil();
            let cell_w = advance as usize;
            let cell_h = (ascent + descent + line_gap).max(px + 2.0) as usize;
            let baseline = (ascent + line_gap * 0.5).round() as i32;
            (cell_w, cell_h, baseline)
        } else {
            (
                (8.0 * scale).round() as usize,
                (16.0 * scale).round() as usize,
                (12.0 * scale).round() as i32,
            )
        };
        Self {
            font_size_px: px,
            cell_w,
            cell_h,
            baseline,
        }
    }
}

impl TryFrom<(&TuiMonoFont, char, f32)> for CachedGlyph {
    type Error = ();

    fn try_from((mono, ch, px): (&TuiMonoFont, char, f32)) -> Result<Self, ()> {
        let font = mono.0.as_ref().ok_or(())?;
        let glyph = font.glyph_id(ch).with_scale(PxScale::from(px));
        let outlined = font.outline_glyph(glyph).ok_or(())?;
        let bounds = outlined.px_bounds();
        let width = (bounds.width().ceil() as usize).max(1);
        let height = (bounds.height().ceil() as usize).max(1);
        let mut alpha = vec![0u8; width * height];
        outlined.draw(|x, y, cov| {
            let ux = x as usize;
            let uy = y as usize;
            if ux < width && uy < height {
                alpha[uy * width + ux] = (cov.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
        });
        Ok(Self {
            offset_x: bounds.min.x.round() as i32,
            offset_y: bounds.min.y.round() as i32,
            width,
            height,
            alpha,
        })
    }
}
