use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Result;
use crate::driver::screenshot::McpClient;
use crate::screenshot::StagedLayout;
use crate::screenshot::stage::{anchor_url, is_loading};

pub(super) struct ScreenshotSession {
    mcp: McpClient,
    saved_layout: Option<Value>,
    original_anchor_url: Option<String>,
}

impl ScreenshotSession {
    pub(super) fn connect() -> Result<Self> {
        let mut session = Self {
            mcp: McpClient::connect()?,
            saved_layout: None,
            original_anchor_url: None,
        };
        let snapshot = session.read_layout()?;
        session.original_anchor_url = anchor_url(&snapshot);
        session.saved_layout = Some(snapshot);
        Ok(session)
    }

    pub(super) fn stage(&mut self, layout: &StagedLayout, timeout_ms: u64) -> Result<bool> {
        if let Some(url) = layout.navigate_url() {
            let _ = self
                .mcp
                .call_tool("browser_navigate", json!({ "url": url }))?;
        }
        let mut last_error = None;
        for attempt in 0..4 {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(800));
            }
            let current = self.read_layout()?;
            let staged = layout.build(&current)?;
            match self.update_layout(&staged) {
                Ok(_) => {
                    last_error = None;
                    break;
                }
                Err(error) => {
                    last_error = Some(error);
                }
            }
        }
        if let Some(error) = last_error {
            return Err(error);
        }
        self.wait_until_loaded(timeout_ms)
    }

    pub(super) fn restore(&mut self) -> Result<()> {
        let Some(original) = self.saved_layout.clone() else {
            return Ok(());
        };
        if let Some(url) = self.original_anchor_url.clone() {
            let _ = self
                .mcp
                .call_tool("browser_navigate", json!({ "url": url }));
        }
        self.update_layout(&original)?;
        self.saved_layout = None;
        Ok(())
    }

    fn read_layout(&mut self) -> Result<Value> {
        let text = self.mcp.call_tool("read_layout", json!({}))?;
        serde_json::from_str(&text)
            .map_err(|error| format!("Failed to parse read_layout snapshot: {error}").into())
    }

    fn update_layout(&mut self, layout: &Value) -> Result<Value> {
        let text = self.mcp.call_tool("update_layout", layout.clone())?;
        serde_json::from_str(&text)
            .map_err(|error| format!("Failed to parse update_layout response: {error}").into())
    }

    fn wait_until_loaded(&mut self, timeout_ms: u64) -> Result<bool> {
        let deadline = Instant::now() + Duration::from_millis(timeout_ms);
        while Instant::now() < deadline {
            let current = self.read_layout()?;
            if !is_loading(&current) {
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(200));
        }
        Ok(false)
    }
}

impl Drop for ScreenshotSession {
    fn drop(&mut self) {
        if let Err(error) = self.restore() {
            eprintln!("vmux dx screenshot: failed to restore original layout: {error}");
        }
    }
}
