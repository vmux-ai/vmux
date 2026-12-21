use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use crate::Result;
use crate::demo::telemetry::{ProcessSample, SamplePhase};
use crate::screenshot::{CaptureFrame, ScreenshotRequest};

#[cfg(not(unix))]
pub(crate) use fallback::Host;
#[cfg(target_os = "macos")]
pub(crate) use macos::Host;
#[cfg(all(unix, not(target_os = "macos")))]
pub(crate) use unix::Host;

#[cfg(not(unix))]
mod fallback;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(unix)]
mod unix;

pub(crate) trait DemoPlatform {
    fn ensure_studio_screenshot_supported() -> Result<()>;

    fn capture_screenshot(request: &ScreenshotRequest) -> Result<CaptureFrame>;

    fn ensure_display_unlocked() -> Result<()>;

    fn os_wallpaper_path() -> Option<PathBuf>;

    fn configure_app_command(command: &mut Command);

    fn sample_processes(
        root_pid: u32,
        demo_app: &Path,
        data_dir: &Path,
        desktop_binary: &str,
        phase: SamplePhase,
    ) -> Option<ProcessSample>;

    fn matching_pids(demo_app: &Path, data_dir: &Path) -> Vec<u32>;

    fn stop_app(app: Child, demo_app: &Path, data_dir: &Path);
}
