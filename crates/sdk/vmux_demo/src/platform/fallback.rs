use std::path::{Path, PathBuf};
use std::process::{Child, Command};

use super::DemoPlatform;
use crate::Result;
use crate::demo::telemetry::{ProcessSample, SamplePhase};
use crate::screenshot::{CaptureFrame, ScreenshotRequest};

pub(crate) struct Host;

impl DemoPlatform for Host {
    fn ensure_studio_screenshot_supported() -> Result<()> {
        Err("vmux dx screenshot requires macOS with Screen Recording permission".into())
    }

    fn capture_screenshot(_request: &ScreenshotRequest) -> Result<CaptureFrame> {
        Err("vmux dx screenshot requires macOS with Screen Recording permission".into())
    }

    fn ensure_display_unlocked() -> Result<()> {
        Ok(())
    }

    fn os_wallpaper_path() -> Option<PathBuf> {
        None
    }

    fn configure_app_command(_command: &mut Command) {}

    fn sample_processes(
        _root_pid: u32,
        _demo_app: &Path,
        _data_dir: &Path,
        _desktop_binary: &str,
        _phase: SamplePhase,
    ) -> Option<ProcessSample> {
        None
    }

    fn matching_pids(_demo_app: &Path, _data_dir: &Path) -> Vec<u32> {
        Vec::new()
    }

    fn stop_app(mut app: Child, _demo_app: &Path, _data_dir: &Path) {
        let _ = app.kill();
        let _ = app.wait();
    }
}
