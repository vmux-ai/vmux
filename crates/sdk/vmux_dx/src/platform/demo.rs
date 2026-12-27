use std::path::PathBuf;

use crate::demo::run::telemetry::ProcessSample;
use crate::demo::screenshot::CaptureFrame;

#[cfg(not(unix))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;

pub(crate) struct StudioScreenshotSupported;

pub(crate) struct CapturedScreenshot(pub(crate) CaptureFrame);

pub(crate) struct DisplayUnlocked;

pub(crate) struct OsWallpaperPath(pub(crate) Option<PathBuf>);

pub(crate) struct AppCommandConfigured;

pub(crate) struct SampledProcesses(pub(crate) Option<ProcessSample>);

pub(crate) struct MatchingPids(pub(crate) Vec<u32>);

pub(crate) struct AppStopped;
