use std::fs::{self, OpenOptions};
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};

use bevy_ecs::message::Message;
use bevy_ecs::prelude::{Component, Entity};

use super::{GoldenError, GoldenMode};

const RGBA_MAGIC: &[u8; 8] = b"VMRGBA01";
const RGBA_HEADER_BYTES: usize = 16;
const MAX_GOLDEN_IMAGE_BYTES: u64 = 64 * 1024 * 1024;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GoldenTolerance {
    pub max_channel_delta: u8,
    pub max_mismatch_ratio: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GoldenDiffReport {
    pub width: u32,
    pub height: u32,
    pub total_pixels: usize,
    pub mismatched_pixels: usize,
    pub max_channel_delta: u8,
    pub mismatch_ratio: f64,
    pub passed: bool,
    pub diff_pixels: Vec<u8>,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct GoldenImageDiffRequest {
    pub target: Entity,
    pub actual: RgbaImage,
    pub expected: RgbaImage,
    pub tolerance: GoldenTolerance,
}

#[derive(Component, Clone, Debug, PartialEq)]
pub struct GoldenImageDiffOutcome {
    pub report: Result<GoldenDiffReport, GoldenError>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GoldenImageCheck {
    pub path: PathBuf,
    pub updated: bool,
    pub report: GoldenDiffReport,
}

#[derive(Clone, Copy)]
struct CheckedPixelCount(usize);

impl TryFrom<&RgbaImage> for CheckedPixelCount {
    type Error = GoldenError;

    fn try_from(image: &RgbaImage) -> Result<Self, Self::Error> {
        let pixels = (image.width as usize)
            .checked_mul(image.height as usize)
            .ok_or(GoldenError::InvalidPixelBuffer {
                width: image.width,
                height: image.height,
                expected_bytes: usize::MAX,
                actual_bytes: image.pixels.len(),
            })?;
        let expected_bytes = pixels
            .checked_mul(4)
            .ok_or(GoldenError::InvalidPixelBuffer {
                width: image.width,
                height: image.height,
                expected_bytes: usize::MAX,
                actual_bytes: image.pixels.len(),
            })?;
        if image.pixels.len() != expected_bytes {
            return Err(GoldenError::InvalidPixelBuffer {
                width: image.width,
                height: image.height,
                expected_bytes,
                actual_bytes: image.pixels.len(),
            });
        }
        Ok(Self(pixels))
    }
}

impl From<&RgbaImage> for Vec<u8> {
    fn from(image: &RgbaImage) -> Self {
        let mut encoded = Self::with_capacity(RGBA_HEADER_BYTES + image.pixels.len());
        encoded.extend_from_slice(RGBA_MAGIC);
        encoded.extend_from_slice(&image.width.to_le_bytes());
        encoded.extend_from_slice(&image.height.to_le_bytes());
        encoded.extend_from_slice(&image.pixels);
        encoded
    }
}

impl TryFrom<(&Path, &[u8])> for RgbaImage {
    type Error = GoldenError;

    fn try_from((path, bytes): (&Path, &[u8])) -> Result<Self, Self::Error> {
        if bytes.len() < RGBA_HEADER_BYTES || &bytes[..8] != RGBA_MAGIC {
            return Err(GoldenError::InvalidGoldenFile {
                path: path.to_path_buf(),
                reason: "missing VMRGBA01 header".to_string(),
            });
        }
        let width_bytes: [u8; 4] =
            bytes[8..12]
                .try_into()
                .map_err(|_| GoldenError::InvalidGoldenFile {
                    path: path.to_path_buf(),
                    reason: "truncated width header".to_string(),
                })?;
        let height_bytes: [u8; 4] =
            bytes[12..16]
                .try_into()
                .map_err(|_| GoldenError::InvalidGoldenFile {
                    path: path.to_path_buf(),
                    reason: "truncated height header".to_string(),
                })?;
        let width = u32::from_le_bytes(width_bytes);
        let height = u32::from_le_bytes(height_bytes);
        let image = Self {
            width,
            height,
            pixels: bytes[RGBA_HEADER_BYTES..].to_vec(),
        };
        let _ = CheckedPixelCount::try_from(&image)?;
        Ok(image)
    }
}

impl TryFrom<(&RgbaImage, &RgbaImage, GoldenTolerance)> for GoldenDiffReport {
    type Error = GoldenError;

    fn try_from(
        (actual, expected, tolerance): (&RgbaImage, &RgbaImage, GoldenTolerance),
    ) -> Result<Self, Self::Error> {
        let total_pixels = CheckedPixelCount::try_from(actual)?.0;
        let _ = CheckedPixelCount::try_from(expected)?;
        if actual.width != expected.width || actual.height != expected.height {
            return Err(GoldenError::DimensionMismatch {
                actual_width: actual.width,
                actual_height: actual.height,
                expected_width: expected.width,
                expected_height: expected.height,
            });
        }
        let mut mismatched_pixels = 0usize;
        let mut max_channel_delta = 0u8;
        let mut diff_pixels = Vec::with_capacity(actual.pixels.len());
        for (a, e) in actual
            .pixels
            .chunks_exact(4)
            .zip(expected.pixels.chunks_exact(4))
        {
            let delta = a[0]
                .abs_diff(e[0])
                .max(a[1].abs_diff(e[1]))
                .max(a[2].abs_diff(e[2]))
                .max(a[3].abs_diff(e[3]));
            if delta > max_channel_delta {
                max_channel_delta = delta;
            }
            if delta > tolerance.max_channel_delta {
                mismatched_pixels += 1;
                diff_pixels.extend_from_slice(&[255, 0, 0, 255]);
            } else {
                diff_pixels.extend_from_slice(&[e[0] / 3, e[1] / 3, e[2] / 3, e[3]]);
            }
        }
        let mismatch_ratio = if total_pixels == 0 {
            0.0
        } else {
            mismatched_pixels as f64 / total_pixels as f64
        };
        let passed = mismatch_ratio <= tolerance.max_mismatch_ratio;
        Ok(Self {
            width: actual.width,
            height: actual.height,
            total_pixels,
            mismatched_pixels,
            max_channel_delta,
            mismatch_ratio,
            passed,
            diff_pixels,
        })
    }
}

impl TryFrom<(&Path, &RgbaImage, GoldenTolerance, GoldenMode)> for GoldenImageCheck {
    type Error = GoldenError;

    fn try_from(
        (path, actual, tolerance, mode): (&Path, &RgbaImage, GoldenTolerance, GoldenMode),
    ) -> Result<Self, Self::Error> {
        let _ = CheckedPixelCount::try_from(actual)?;
        match mode {
            GoldenMode::Update => {
                if let Some(parent) = path.parent()
                    && !parent.as_os_str().is_empty()
                {
                    fs::create_dir_all(parent).map_err(|error| GoldenError::Io {
                        path: parent.to_path_buf(),
                        message: error.to_string(),
                    })?;
                }
                let encoded = Vec::<u8>::from(actual);
                let mut file = OpenOptions::new()
                    .write(true)
                    .create(true)
                    .truncate(true)
                    .open(path)
                    .map_err(|error| GoldenError::Io {
                        path: path.to_path_buf(),
                        message: error.to_string(),
                    })?;
                file.write_all(&encoded).map_err(|error| GoldenError::Io {
                    path: path.to_path_buf(),
                    message: error.to_string(),
                })?;
                let report = GoldenDiffReport::try_from((actual, actual, tolerance))?;
                Ok(Self {
                    path: path.to_path_buf(),
                    updated: true,
                    report,
                })
            }
            GoldenMode::Verify => {
                if !path.exists() {
                    return Err(GoldenError::MissingGolden {
                        path: path.to_path_buf(),
                    });
                }
                let file =
                    OpenOptions::new()
                        .read(true)
                        .open(path)
                        .map_err(|error| GoldenError::Io {
                            path: path.to_path_buf(),
                            message: error.to_string(),
                        })?;
                let mut bytes = Vec::new();
                file.take(MAX_GOLDEN_IMAGE_BYTES)
                    .read_to_end(&mut bytes)
                    .map_err(|error| GoldenError::Io {
                        path: path.to_path_buf(),
                        message: error.to_string(),
                    })?;
                let expected = RgbaImage::try_from((path, bytes.as_slice()))?;
                let report = GoldenDiffReport::try_from((actual, &expected, tolerance))?;
                if !report.passed {
                    return Err(GoldenError::ImageMismatch {
                        path: path.to_path_buf(),
                        report,
                    });
                }
                Ok(Self {
                    path: path.to_path_buf(),
                    updated: false,
                    report,
                })
            }
        }
    }
}
