#[cfg(target_os = "macos")]
use std::thread;
#[cfg(target_os = "macos")]
use std::time::Duration;

use crate::Result;
use crate::screenshot::{CaptureFrame, ScreenshotRequest};

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod mcp;

pub(crate) struct StudioScreenshotDriver;

impl StudioScreenshotDriver {
    #[cfg(target_os = "macos")]
    pub(crate) fn capture_batch(requests: &[ScreenshotRequest]) -> Result<Vec<CaptureFrame>> {
        let needs_staging = requests
            .iter()
            .any(|request| !request.stage_urls.is_empty());
        let mut session = if needs_staging {
            let mut mcp = mcp::McpLayoutSession::connect()?;
            let _ = mcp.snapshot()?;
            Some(mcp)
        } else {
            None
        };
        let mut frames = Vec::with_capacity(requests.len());
        for request in requests {
            if let Some(mcp) = session.as_mut()
                && !request.stage_urls.is_empty()
            {
                let updated = mcp.stage(&request.staged_layout())?;
                mcp.focus_last_tab(&updated)?;
                if !mcp.wait_until_loaded(6_000)? {
                    eprintln!(
                        "vmux dx screenshot: timed out waiting for {} to finish loading; capturing anyway",
                        request.output.display()
                    );
                }
                thread::sleep(Duration::from_millis(request.settle_ms));
            }
            frames.push(macos::MacosCapture::run(request)?);
        }
        if let Some(mut mcp) = session {
            mcp.restore()?;
        }
        Ok(frames)
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn capture_batch(_requests: &[ScreenshotRequest]) -> Result<Vec<CaptureFrame>> {
        Err("vmux dx screenshot requires macOS with Screen Recording permission".into())
    }
}
