use std::thread;
use std::time::{Duration, SystemTime};

use serde_json::{Value, json};

use crate::Result;
use crate::screenshot::StagedLayout;
use crate::screenshot::preset::{CaptureTrigger, ConversationStage, DEFAULT_PROFILE};
use crate::screenshot::stage::LayoutSnapshot;
use crate::storage::screenshot_mcp::{McpClient, McpTransport};

pub(super) struct ScreenshotSession {
    mcp: McpClient,
    saved_layout: Option<Value>,
    original_anchor_url: Option<String>,
}

impl ScreenshotSession {
    pub(super) fn connect(profile: Option<&str>) -> Result<Self> {
        let mut session = Self {
            mcp: McpClient::connect(profile, DEFAULT_PROFILE)?,
            saved_layout: None,
            original_anchor_url: None,
        };
        let snapshot = session.read_layout()?;
        session.original_anchor_url = LayoutSnapshot(&snapshot).anchor_url();
        session.saved_layout = Some(snapshot);
        Ok(session)
    }

    pub(super) fn available_acp_agents(&self) -> Vec<String> {
        McpTransport.available_acp_agents(&self.mcp)
    }

    pub(super) fn default_seed(&self) -> u64 {
        McpTransport.default_seed(&self.mcp)
    }

    pub(super) fn stage_conversation(
        &mut self,
        stage: &ConversationStage,
        agent: &str,
    ) -> Result<String> {
        let wire = ConversationStageWire(stage);
        let sid = wire.parse_started_sid(&McpTransport.call_tool(
            &mut self.mcp,
            "start_session",
            wire.args(agent),
        )?)?;
        let deadline = SystemTime::now().checked_add(Duration::from_millis(stage.timeout_ms));
        while deadline.is_none_or(|deadline| SystemTime::now() < deadline) {
            let status_raw =
                McpTransport.call_tool(&mut self.mcp, "session_status", json!({ "sid": sid }))?;
            if wire.is_ready(&sid, &status_raw)?
                && (stage.capture_on == CaptureTrigger::AwaitingApproval
                    || !LayoutSnapshot(&self.read_layout()?).is_loading())
            {
                return Ok(sid);
            }
            thread::sleep(Duration::from_millis(400));
        }
        Err(format!(
            "Timed out waiting for ACP session '{sid}' to reach {} after {}ms",
            stage.capture_on, stage.timeout_ms
        )
        .into())
    }

    pub(super) fn stage(&mut self, layout: &StagedLayout, timeout_ms: u64) -> Result<bool> {
        if let Some(url) = layout.navigate_url() {
            let _ =
                McpTransport.call_tool(&mut self.mcp, "browser_navigate", json!({ "url": url }))?;
        }
        LayoutStageRetry(self).run(layout)?;
        let deadline = SystemTime::now().checked_add(Duration::from_millis(timeout_ms));
        while deadline.is_none_or(|deadline| SystemTime::now() < deadline) {
            if !LayoutSnapshot(&self.read_layout()?).is_loading() {
                return Ok(true);
            }
            thread::sleep(Duration::from_millis(200));
        }
        Ok(false)
    }

    pub(super) fn restore(&mut self) -> Result<()> {
        let Some(original) = self.saved_layout.clone() else {
            return Ok(());
        };
        if let Some(url) = self.original_anchor_url.clone() {
            let _ =
                McpTransport.call_tool(&mut self.mcp, "browser_navigate", json!({ "url": url }));
        }
        let _ = McpTransport.call_tool(&mut self.mcp, "update_layout", original)?;
        self.saved_layout = None;
        Ok(())
    }

    fn read_layout(&mut self) -> Result<Value> {
        let text = McpTransport.call_tool(&mut self.mcp, "read_layout", json!({}))?;
        serde_json::from_str(&text)
            .map_err(|error| format!("Failed to parse read_layout snapshot: {error}").into())
    }
}

impl Drop for ScreenshotSession {
    fn drop(&mut self) {
        if let Err(error) = self.restore() {
            eprintln!("vmux dx screenshot: failed to restore original layout: {error}");
        }
    }
}

struct ConversationStageWire<'a>(&'a ConversationStage);

impl ConversationStageWire<'_> {
    fn args(&self, agent: &str) -> Value {
        let mut arguments = json!({
            "prompt": self.0.prompt,
            "agent": agent,
        });
        if let Some(cwd) = &self.0.cwd
            && let Some(obj) = arguments.as_object_mut()
        {
            obj.insert("cwd".to_owned(), json!(cwd.display().to_string()));
        }
        arguments
    }

    fn parse_started_sid(&self, raw: &str) -> Result<String> {
        let started: Value = serde_json::from_str(raw)
            .map_err(|error| format!("Failed to parse start_session response: {error}"))?;
        started
            .get("sid")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .map(str::to_owned)
            .ok_or_else(|| "start_session response is missing 'sid'".into())
    }

    fn is_ready(&self, sid: &str, raw: &str) -> Result<bool> {
        let status: Value = serde_json::from_str(raw)
            .map_err(|error| format!("Failed to parse session_status response: {error}"))?;
        let state = status
            .get("state")
            .and_then(Value::as_str)
            .unwrap_or("unknown");
        if state == "error" {
            let message = status
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("unknown session error");
            return Err(format!("ACP session '{sid}' failed: {message}").into());
        }
        let assistant_messages = status
            .get("assistant_messages")
            .and_then(Value::as_u64)
            .unwrap_or(0);
        Ok(match self.0.capture_on {
            CaptureTrigger::AwaitingApproval => state == "awaiting_approval",
            CaptureTrigger::Complete => state == "idle" && assistant_messages > 0,
        })
    }
}

struct LayoutStageRetry<'a>(&'a mut ScreenshotSession);

impl LayoutStageRetry<'_> {
    fn run(self, layout: &StagedLayout) -> Result<()> {
        let mut last_error = None;
        for attempt in 0..4 {
            if attempt > 0 {
                thread::sleep(Duration::from_millis(800));
            }
            let current = self.0.read_layout()?;
            let staged = layout.build(&current)?;
            match McpTransport.call_tool(&mut self.0.mcp, "update_layout", staged) {
                Ok(_) => return Ok(()),
                Err(error) => last_error = Some(error),
            }
        }
        Err(last_error.unwrap_or_else(|| "Failed to stage screenshot layout".into()))
    }
}
