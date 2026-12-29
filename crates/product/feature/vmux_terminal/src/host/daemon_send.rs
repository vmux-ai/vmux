use std::time::Duration;

use serde_json::{Value, json};
use tokio::time;
use vmux_api::protocol::{
    AgentCommandResult, AgentPayload, AgentRequest, AgentRequestId, ClientMessage, ProcessId,
    ProcessInfo, ServiceMessage,
};
use vmux_profile::ServicePaths;
use vmux_transport::service::ServiceConnection;

use super::AgentTerminalSend;

pub(super) struct DaemonTerminalSend {
    pub(super) bytes: Vec<u8>,
    pub(super) terminal: Option<String>,
    pub(super) target: Option<String>,
    pub(super) daemon_query: String,
    pub(super) anchor: Option<ProcessId>,
    pub(super) profile: Option<String>,
}

impl DaemonTerminalSend {
    pub(super) async fn execute(self) -> Result<Value, String> {
        let text = match self.send_desktop().await {
            Ok(text) => text,
            Err(desktop_err) => self.send_daemon(desktop_err).await?,
        };
        Ok(json!({ "content": [{ "type": "text", "text": text }] }))
    }

    async fn send_desktop(&self) -> Result<String, String> {
        let text = String::from_utf8(self.bytes.clone()).unwrap_or_default();
        let request = AgentRequest::try_from(AgentPayload(&AgentTerminalSend {
            text,
            terminal: self.terminal.clone(),
            target: self.target.clone(),
            raw_bytes: Some(self.bytes.clone()),
        }))?;
        let request_id = AgentRequestId::new();
        let timeout = Duration::from_secs(65);
        let socket = ServicePaths::from(self.profile.as_deref()).socket();
        let conn = time::timeout(timeout, ServiceConnection::connect(&socket))
            .await
            .map_err(|_| "timed out connecting to vmux_service".to_string())?
            .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
        time::timeout(
            timeout,
            conn.send(&ClientMessage::AgentRequest {
                request_id,
                anchor: self.anchor,
                request,
            }),
        )
        .await
        .map_err(|_| "timed out sending agent command".to_string())?
        .map_err(|error| format!("cannot send agent command: {error}"))?;
        loop {
            let msg = time::timeout(timeout, conn.recv())
                .await
                .map_err(|_| "timed out waiting for command response".to_string())?
                .map_err(|error| format!("cannot read command response: {error}"))?
                .ok_or_else(|| "vmux_service disconnected".to_string())?;
            match msg {
                ServiceMessage::AgentCommandResult {
                    request_id: received,
                    result,
                } if received == request_id => {
                    return match result {
                        AgentCommandResult::Ok => Ok("ok".to_string()),
                        AgentCommandResult::Text(text) => Ok(text),
                        AgentCommandResult::Error(message) => Err(message),
                    };
                }
                ServiceMessage::Error { message } => return Err(message),
                _ => {}
            }
        }
    }

    async fn send_daemon(self, desktop_err: String) -> Result<String, String> {
        let timeout = Duration::from_secs(15);
        let socket = ServicePaths::from(self.profile.as_deref()).socket();
        let conn = time::timeout(timeout, ServiceConnection::connect(&socket))
            .await
            .map_err(|_| desktop_err.clone())?
            .map_err(|_| desktop_err.clone())?;
        time::timeout(timeout, conn.send(&ClientMessage::ListProcesses))
            .await
            .map_err(|_| desktop_err.clone())?
            .map_err(|_| desktop_err.clone())?;
        let processes = loop {
            let msg = time::timeout(timeout, conn.recv())
                .await
                .map_err(|_| desktop_err.clone())?
                .map_err(|_| desktop_err.clone())?
                .ok_or_else(|| desktop_err.clone())?;
            match msg {
                ServiceMessage::ProcessList { processes } => break processes,
                ServiceMessage::Error { .. } => return Err(desktop_err),
                _ => {}
            }
        };
        let process_id = DaemonProcessLookup(&processes)
            .find(&self.daemon_query)
            .map_err(|_| desktop_err)?
            .id;
        conn.send(&ClientMessage::ProcessInput {
            process_id,
            data: self.bytes,
        })
        .await
        .map_err(|error| format!("cannot send ProcessInput: {error}"))?;
        let _ = conn.send(&ClientMessage::ListProcesses).await;
        let _ = time::timeout(Duration::from_secs(2), conn.recv()).await;
        Ok("ok".to_string())
    }
}

struct DaemonProcessLookup<'a>(&'a [ProcessInfo]);

impl<'a> DaemonProcessLookup<'a> {
    fn find(self, query: &str) -> Result<&'a ProcessInfo, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Err("session target cannot be empty".to_string());
        }
        if let Ok(id) = trimmed.parse::<ProcessId>() {
            return self
                .0
                .iter()
                .find(|proc| proc.id == id)
                .ok_or_else(|| format!("session not found: {trimmed}"));
        }
        if let Ok(pid) = trimmed.parse::<u32>()
            && let Some(found) = self.0.iter().find(|proc| proc.pid == pid)
        {
            return Ok(found);
        }
        let matches: Vec<&ProcessInfo> = self
            .0
            .iter()
            .filter(|proc| proc.id.to_string().starts_with(trimmed))
            .collect();
        match matches.as_slice() {
            [single] => Ok(*single),
            [] => Err(format!("session not found: {trimmed}")),
            _ => Err(format!("ambiguous session target: {trimmed}")),
        }
    }
}
