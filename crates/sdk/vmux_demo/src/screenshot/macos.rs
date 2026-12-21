use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::Result;
use crate::screenshot::{BackdropKind, CaptureFrame, DEFAULT_SETTLE_MS, ScreenshotRequest};

const CAPTURE_SCRIPT: &str = include_str!("capture.swift");
static NEXT_CAPTURE_ID: AtomicU64 = AtomicU64::new(0);

struct ScratchDir(PathBuf);

impl ScratchDir {
    fn create(prefix: &str) -> Result<Self> {
        let nanos = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
        let seq = NEXT_CAPTURE_ID.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("{prefix}-{}-{nanos}-{seq}", std::process::id()));
        fs::create_dir_all(&path)?;
        Ok(Self(path))
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for ScratchDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub(crate) struct MacosCapture;

impl MacosCapture {
    pub(crate) fn run(request: &ScreenshotRequest) -> Result<CaptureFrame> {
        if request.backdrop == BackdropKind::Custom
            && let Some(wallpaper) = &request.wallpaper
            && !wallpaper.is_file()
        {
            return Err(format!("Wallpaper file not found: {}", wallpaper.display()).into());
        }
        if let Some(parent) = request.output.parent()
            && !parent.as_os_str().is_empty()
        {
            fs::create_dir_all(parent)?;
        }
        let temp = ScratchDir::create("vmux-dx-screenshot")?;
        let script_path = temp.path().join("capture.swift");
        vmux_path::AtomicFile::write_with_mode(&script_path, CAPTURE_SCRIPT.as_bytes(), 0o600)?;
        let wallpaper_arg = request
            .wallpaper
            .as_ref()
            .map(|path| path.as_os_str().to_os_string())
            .unwrap_or_default();
        let backdrop_settle_ms = if request.stage_pages.is_empty() {
            request.settle_ms
        } else {
            DEFAULT_SETTLE_MS
        };
        let pid_arg = request.pid.map(|pid| pid.to_string()).unwrap_or_default();
        let output = Command::new("/usr/bin/swift")
            .arg(&script_path)
            .arg(&request.output)
            .arg(request.format.as_str())
            .arg(request.backdrop.as_str())
            .arg(request.theme.as_str())
            .arg(request.padding.to_string())
            .arg(&request.app)
            .arg(backdrop_settle_ms.to_string())
            .arg(wallpaper_arg)
            .arg(pid_arg)
            .output()?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            if stderr.is_empty() {
                return Err(format!(
                    "Studio screenshot capture failed with exit status {}",
                    output.status
                )
                .into());
            }
            return Err(stderr.into());
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let frame_line = stdout
            .lines()
            .rev()
            .find(|line| line.starts_with("FRAME "))
            .ok_or("Studio screenshot helper did not report capture geometry")?;
        CaptureFrame::parse_line(frame_line)
    }
}
