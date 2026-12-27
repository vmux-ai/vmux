use std::error::Error;
use std::fmt;
use std::path::PathBuf;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::MessageReader;
use bevy_ecs::prelude::{Commands, Resource};

pub use image::{
    GoldenDiffReport, GoldenImageCheck, GoldenImageDiffOutcome, GoldenImageDiffRequest,
    GoldenTolerance, RgbaImage,
};
pub use text::{GoldenTextCheck, GoldenTextDiff, GoldenTextDiffOutcome, GoldenTextDiffRequest};

mod image;
mod text;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GoldenDiffPlugin;

#[derive(Resource)]
struct GoldenDiffRegistered;

impl Plugin for GoldenDiffPlugin {
    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<GoldenDiffRegistered>() {
            return;
        }
        app.insert_resource(GoldenDiffRegistered)
            .add_message::<GoldenImageDiffRequest>()
            .add_message::<GoldenTextDiffRequest>()
            .add_systems(Update, (evaluate_image_diffs, evaluate_text_diffs));
    }

    fn is_unique(&self) -> bool {
        false
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum GoldenMode {
    #[default]
    Verify,
    Update,
}

#[derive(Clone, Debug, PartialEq)]
pub enum GoldenError {
    InvalidPixelBuffer {
        width: u32,
        height: u32,
        expected_bytes: usize,
        actual_bytes: usize,
    },
    DimensionMismatch {
        actual_width: u32,
        actual_height: u32,
        expected_width: u32,
        expected_height: u32,
    },
    InvalidGoldenFile {
        path: PathBuf,
        reason: String,
    },
    Io {
        path: PathBuf,
        message: String,
    },
    MissingGolden {
        path: PathBuf,
    },
    ImageMismatch {
        path: PathBuf,
        report: GoldenDiffReport,
    },
    TextMismatch {
        path: PathBuf,
        diff: GoldenTextDiff,
    },
}

impl fmt::Display for GoldenError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidPixelBuffer {
                width,
                height,
                expected_bytes,
                actual_bytes,
            } => write!(
                formatter,
                "invalid RGBA pixel buffer for {width}x{height}: expected {expected_bytes} bytes, got {actual_bytes}"
            ),
            Self::DimensionMismatch {
                actual_width,
                actual_height,
                expected_width,
                expected_height,
            } => write!(
                formatter,
                "golden image dimension mismatch: actual {actual_width}x{actual_height}, expected {expected_width}x{expected_height}"
            ),
            Self::InvalidGoldenFile { path, reason } => {
                write!(
                    formatter,
                    "invalid golden file {}: {reason}",
                    path.display()
                )
            }
            Self::Io { path, message } => {
                write!(
                    formatter,
                    "golden file I/O error at {}: {message}",
                    path.display()
                )
            }
            Self::MissingGolden { path } => write!(
                formatter,
                "missing golden file {} (rerun with GoldenMode::Update to create it)",
                path.display()
            ),
            Self::ImageMismatch { path, report } => write!(
                formatter,
                "golden image mismatch at {}: {}/{} pixels differ (ratio {:.6}, max channel delta {})",
                path.display(),
                report.mismatched_pixels,
                report.total_pixels,
                report.mismatch_ratio,
                report.max_channel_delta
            ),
            Self::TextMismatch { path, diff } => write!(
                formatter,
                "golden text mismatch at {} ({} changed lines):\n{}",
                path.display(),
                diff.changed_lines,
                diff.unified_diff
            ),
        }
    }
}

impl Error for GoldenError {}

fn evaluate_image_diffs(mut reader: MessageReader<GoldenImageDiffRequest>, mut commands: Commands) {
    for request in reader.read() {
        let report =
            GoldenDiffReport::try_from((&request.actual, &request.expected, request.tolerance));
        commands
            .entity(request.target)
            .insert(GoldenImageDiffOutcome { report });
    }
}

fn evaluate_text_diffs(mut reader: MessageReader<GoldenTextDiffRequest>, mut commands: Commands) {
    for request in reader.read() {
        let report = GoldenTextDiff::from((request.actual.as_str(), request.expected.as_str()));
        commands
            .entity(request.target)
            .insert(GoldenTextDiffOutcome { report });
    }
}
