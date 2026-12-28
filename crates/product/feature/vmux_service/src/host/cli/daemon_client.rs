use std::time::Duration;

use serde_json::json;
use vmux_api::protocol::{ClientMessage, ProcessId, ProcessInfo, ServiceMessage};
use vmux_transport::service::ServiceConnection;

pub(super) struct DaemonSessionClient {
    pub(super) profile: Option<String>,
}

impl DaemonSessionClient {
    pub(super) async fn connect(&self) -> Result<ServiceConnection, String> {
        let socket = vmux_profile::ServicePaths::from(self.profile.as_deref()).socket();
        tokio::time::timeout(Duration::from_secs(15), ServiceConnection::connect(&socket))
            .await
            .map_err(|_| "timed out connecting to vmux_service".to_string())?
            .map_err(|error| format!("cannot connect to vmux_service: {error}"))
    }

    pub(super) async fn list_processes(&self) -> Result<Vec<ProcessInfo>, String> {
        let conn = self.connect().await?;
        let timeout = Duration::from_secs(15);
        tokio::time::timeout(timeout, conn.send(&ClientMessage::ListProcesses))
            .await
            .map_err(|_| "timed out sending ListProcesses".to_string())?
            .map_err(|error| format!("cannot send ListProcesses: {error}"))?;
        loop {
            let msg = tokio::time::timeout(timeout, conn.recv())
                .await
                .map_err(|_| "timed out waiting for daemon session list".to_string())?
                .map_err(|error| format!("cannot read daemon session list: {error}"))?
                .ok_or_else(|| "vmux_service disconnected".to_string())?;
            match msg {
                ServiceMessage::ProcessList { processes } => return Ok(processes),
                ServiceMessage::Error { message } => return Err(message),
                _ => {}
            }
        }
    }

    pub(super) async fn create_process(
        &self,
        process_id: ProcessId,
        request: ClientMessage,
    ) -> Result<u32, String> {
        let conn = self.connect().await?;
        let timeout = Duration::from_secs(15);
        tokio::time::timeout(timeout, conn.send(&request))
            .await
            .map_err(|_| "timed out sending CreateProcess".to_string())?
            .map_err(|error| format!("cannot send CreateProcess: {error}"))?;
        let pid = loop {
            let msg = tokio::time::timeout(timeout, conn.recv())
                .await
                .map_err(|_| "timed out waiting for ProcessCreated".to_string())?
                .map_err(|error| format!("cannot read ProcessCreated: {error}"))?
                .ok_or_else(|| "vmux_service disconnected".to_string())?;
            match msg {
                ServiceMessage::ProcessCreated {
                    process_id: id,
                    pid,
                } if id == process_id => break pid,
                ServiceMessage::ProcessCreateFailed {
                    process_id: id,
                    reason,
                } if id == process_id => return Err(reason),
                ServiceMessage::Error { message } => return Err(message),
                _ => {}
            }
        };
        let _ = conn
            .send(&ClientMessage::DetachProcess { process_id })
            .await;
        let _ = conn.send(&ClientMessage::ListProcesses).await;
        let _ = tokio::time::timeout(Duration::from_secs(2), conn.recv()).await;
        Ok(pid)
    }
}

pub(super) struct DaemonProcessMatcher<'a>(pub(super) &'a [ProcessInfo]);

impl<'a> DaemonProcessMatcher<'a> {
    pub(super) fn find(self, query: &str) -> Result<&'a ProcessInfo, String> {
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

pub(super) struct SessionListFormatter<'a>(pub(super) &'a [ProcessInfo]);

impl SessionListFormatter<'_> {
    pub(super) fn format(self, json_out: bool) -> String {
        if json_out {
            let rows: Vec<_> = self
                .0
                .iter()
                .map(|proc| {
                    json!({
                        "id": proc.id.to_string(),
                        "pid": proc.pid,
                        "shell": proc.shell,
                        "cwd": proc.cwd,
                        "cols": proc.cols,
                        "rows": proc.rows,
                        "created_at_secs": proc.created_at_secs,
                    })
                })
                .collect();
            return serde_json::Value::Array(rows).to_string();
        }
        self.0
            .iter()
            .map(|proc| {
                format!(
                    "{}\t{}\t{}x{}\t{}\t{}",
                    proc.id, proc.pid, proc.cols, proc.rows, proc.shell, proc.cwd
                )
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
