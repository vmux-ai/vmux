use std::env;
use std::io::Cursor;
use std::path::{Component as PathComponent, Path};

use image::{ImageFormat, Rgba, RgbaImage};

pub(in crate::host) struct SimulatorPathCheck<'a> {
    pub(in crate::host) raw: &'a str,
    pub(in crate::host) field: &'a str,
    pub(in crate::host) roots: Option<(&'a Path, Option<&'a Path>)>,
}

impl TryFrom<SimulatorPathCheck<'_>> for String {
    type Error = String;

    fn try_from(check: SimulatorPathCheck<'_>) -> Result<Self, Self::Error> {
        let owned_temp;
        let owned_cwd;
        let (temp_root, cwd) = match check.roots {
            Some(roots) => roots,
            None => {
                owned_temp = env::temp_dir();
                owned_cwd = env::current_dir().ok();
                (owned_temp.as_path(), owned_cwd.as_deref())
            }
        };
        let field = check.field;
        let trimmed = check.raw.trim();
        if trimmed.is_empty()
            || trimmed.starts_with('-')
            || trimmed.contains('\0')
            || trimmed.chars().any(char::is_control)
            || Path::new(trimmed)
                .components()
                .any(|component| matches!(component, PathComponent::ParentDir))
        {
            return Err(format!("invalid {field} path"));
        }
        let usable_cwd = cwd.filter(|path| path.parent().is_some());
        let requested = Path::new(trimmed);
        if !requested.is_absolute() {
            if let Some(cwd) = usable_cwd
                && let Ok(scoped) = vmux_path::ScopedPath::try_from((cwd, requested))
            {
                return Ok(scoped.as_path().to_string_lossy().into_owned());
            }
            return Err(format!(
                "invalid {field} path: must be inside the workspace directory"
            ));
        }
        if temp_root.parent().is_some()
            && let Ok(scoped) = vmux_path::ScopedPath::try_from((temp_root, requested))
        {
            return Ok(scoped.as_path().to_string_lossy().into_owned());
        }
        if let Some(cwd) = usable_cwd
            && let Ok(scoped) = vmux_path::ScopedPath::try_from((cwd, requested))
        {
            return Ok(scoped.as_path().to_string_lossy().into_owned());
        }
        Err(format!(
            "invalid {field} path: must be inside the workspace or temp directory"
        ))
    }
}

pub(in crate::host) struct VisualDiffOutcome {
    pub(in crate::host) width: u32,
    pub(in crate::host) height: u32,
    pub(in crate::host) mismatched_pixels: u64,
    pub(in crate::host) total_pixels: u64,
    pub(in crate::host) diff_ratio_bps: u32,
    pub(in crate::host) diff_png: Vec<u8>,
}

pub(in crate::host) struct PngVisualDiff<'a> {
    pub(in crate::host) baseline: &'a [u8],
    pub(in crate::host) current: &'a [u8],
    pub(in crate::host) channel_threshold: u8,
}

impl TryFrom<PngVisualDiff<'_>> for VisualDiffOutcome {
    type Error = String;

    fn try_from(diff: PngVisualDiff<'_>) -> Result<Self, Self::Error> {
        let base_img = image::load_from_memory_with_format(diff.baseline, ImageFormat::Png)
            .map_err(|error| format!("invalid baseline PNG: {error}"))?
            .to_rgba8();
        let curr_img = image::load_from_memory_with_format(diff.current, ImageFormat::Png)
            .map_err(|error| format!("invalid current PNG: {error}"))?
            .to_rgba8();
        if base_img.dimensions() != curr_img.dimensions() {
            return Err(format!(
                "visual diff dimension mismatch: baseline {}x{} vs current {}x{}",
                base_img.width(),
                base_img.height(),
                curr_img.width(),
                curr_img.height()
            ));
        }
        let (width, height) = base_img.dimensions();
        let total_pixels = u64::from(width) * u64::from(height);
        let mut mismatched_pixels = 0u64;
        let mut diff_img = RgbaImage::new(width, height);
        for (x, y, base_px) in base_img.enumerate_pixels() {
            let curr_px = curr_img.get_pixel(x, y);
            let changed = (0..4).any(|channel| {
                base_px[channel].abs_diff(curr_px[channel]) > diff.channel_threshold
            });
            if changed {
                mismatched_pixels += 1;
                diff_img.put_pixel(x, y, Rgba([239, 68, 68, 255]));
            } else {
                let luma = ((u16::from(curr_px[0]) * 77
                    + u16::from(curr_px[1]) * 150
                    + u16::from(curr_px[2]) * 29)
                    >> 8) as u8;
                let dimmed = luma / 2;
                diff_img.put_pixel(x, y, Rgba([dimmed, dimmed, dimmed, 255]));
            }
        }
        let diff_ratio_bps = mismatched_pixels
            .saturating_mul(10_000)
            .checked_div(total_pixels)
            .unwrap_or(0)
            .min(10_000) as u32;
        let mut diff_png = Vec::new();
        diff_img
            .write_to(&mut Cursor::new(&mut diff_png), ImageFormat::Png)
            .map_err(|error| format!("failed to encode diff PNG: {error}"))?;
        Ok(Self {
            width,
            height,
            mismatched_pixels,
            total_pixels,
            diff_ratio_bps,
            diff_png,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn solid_png(width: u32, height: u32, pixel: [u8; 4]) -> Vec<u8> {
        let img = RgbaImage::from_pixel(width, height, Rgba(pixel));
        let mut bytes = Vec::new();
        img.write_to(&mut Cursor::new(&mut bytes), ImageFormat::Png)
            .unwrap();
        bytes
    }

    #[test]
    fn identical_pngs_report_zero_visual_diff() {
        let baseline = solid_png(4, 4, [24, 32, 48, 255]);
        let current = solid_png(4, 4, [24, 32, 48, 255]);
        let outcome = VisualDiffOutcome::try_from(PngVisualDiff {
            baseline: &baseline,
            current: &current,
            channel_threshold: 4,
        })
        .unwrap();
        assert_eq!(outcome.mismatched_pixels, 0);
        assert_eq!(outcome.total_pixels, 16);
        assert_eq!(outcome.diff_ratio_bps, 0);
        assert!(!outcome.diff_png.is_empty());
    }

    #[test]
    fn differing_pngs_report_exact_ratio_and_crimson_highlights() {
        let baseline = solid_png(2, 2, [20, 20, 20, 255]);
        let mut curr = RgbaImage::from_pixel(2, 2, Rgba([20, 20, 20, 255]));
        curr.put_pixel(1, 0, Rgba([220, 220, 220, 255]));
        let mut current = Vec::new();
        curr.write_to(&mut Cursor::new(&mut current), ImageFormat::Png)
            .unwrap();

        let outcome = VisualDiffOutcome::try_from(PngVisualDiff {
            baseline: &baseline,
            current: &current,
            channel_threshold: 4,
        })
        .unwrap();
        assert_eq!(outcome.mismatched_pixels, 1);
        assert_eq!(outcome.total_pixels, 4);
        assert_eq!(outcome.diff_ratio_bps, 2500);
        let decoded = image::load_from_memory_with_format(&outcome.diff_png, ImageFormat::Png)
            .unwrap()
            .to_rgba8();
        assert_eq!(*decoded.get_pixel(1, 0), Rgba([239, 68, 68, 255]));
    }

    #[test]
    fn dimension_mismatch_returns_error() {
        let baseline = solid_png(4, 4, [0, 0, 0, 255]);
        let current = solid_png(8, 4, [0, 0, 0, 255]);
        let error = VisualDiffOutcome::try_from(PngVisualDiff {
            baseline: &baseline,
            current: &current,
            channel_threshold: 4,
        })
        .err()
        .unwrap();
        assert!(error.contains("dimension mismatch"));
    }
}
