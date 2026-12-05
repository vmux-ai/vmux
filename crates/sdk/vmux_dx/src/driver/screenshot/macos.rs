use std::fs;
use std::process::Command;

use crate::Result;
use crate::execution::Execution;
use crate::screenshot::{BackdropKind, CaptureFrame, DEFAULT_SETTLE_MS, ScreenshotRequest};
use crate::temporary::Temporary;

const CAPTURE_SCRIPT: &str = include_str!("capture.swift");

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
        let temp = Temporary::create(&std::env::temp_dir(), "vmux-dx-screenshot")?;
        let script_path = temp.path().join("capture.swift");
        fs::write(&script_path, CAPTURE_SCRIPT)?;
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
        let mut command = Command::new("/usr/bin/swift");
        command
            .arg(&script_path)
            .arg(&request.output)
            .arg(request.format.as_str())
            .arg(request.backdrop.as_str())
            .arg(request.theme.as_str())
            .arg(request.padding.to_string())
            .arg(&request.app)
            .arg(backdrop_settle_ms.to_string())
            .arg(wallpaper_arg)
            .arg(pid_arg);
        let output = Execution::new(command).output_any(None)?;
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
