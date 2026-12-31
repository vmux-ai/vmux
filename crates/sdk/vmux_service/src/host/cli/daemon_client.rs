use std::fmt;
use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::time::Duration;

use serde_json::json;
use tokio::time;
use vmux_api::protocol::{ClientMessage, ProcessId, ProcessInfo, ServiceMessage};
use vmux_transport::service::{
    ServiceConnect, ServiceConnection, ServiceConnectionRecv, ServiceConnectionSend,
};

pub(super) struct DaemonConnect {
    pub(super) profile: Option<String>,
}

impl IntoFuture for DaemonConnect {
    type Output = Result<ServiceConnection, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Result<ServiceConnection, String>> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let socket = vmux_profile::ServicePaths::from(self.profile.as_deref()).socket();
            time::timeout(Duration::from_secs(15), ServiceConnect(&socket))
                .await
                .map_err(|_| "timed out connecting to vmux_service".to_string())?
                .map_err(|error| format!("cannot connect to vmux_service: {error}"))
        })
    }
}

pub(super) struct DaemonProcessList {
    pub(super) profile: Option<String>,
}

impl IntoFuture for DaemonProcessList {
    type Output = Result<Vec<ProcessInfo>, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Result<Vec<ProcessInfo>, String>> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let conn = DaemonConnect {
                profile: self.profile,
            }
            .await?;
            let timeout = Duration::from_secs(15);
            time::timeout(
                timeout,
                ServiceConnectionSend {
                    connection: &conn,
                    message: &ClientMessage::ListProcesses,
                },
            )
            .await
            .map_err(|_| "timed out sending ListProcesses".to_string())?
            .map_err(|error| format!("cannot send ListProcesses: {error}"))?;
            loop {
                let msg = time::timeout(timeout, ServiceConnectionRecv(&conn))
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
        })
    }
}

pub(super) struct DaemonProcessCreate {
    pub(super) profile: Option<String>,
    pub(super) process_id: ProcessId,
    pub(super) request: ClientMessage,
}

impl IntoFuture for DaemonProcessCreate {
    type Output = Result<u32, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Result<u32, String>> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let conn = DaemonConnect {
                profile: self.profile,
            }
            .await?;
            let timeout = Duration::from_secs(15);
            time::timeout(
                timeout,
                ServiceConnectionSend {
                    connection: &conn,
                    message: &self.request,
                },
            )
            .await
            .map_err(|_| "timed out sending CreateProcess".to_string())?
            .map_err(|error| format!("cannot send CreateProcess: {error}"))?;
            let pid = loop {
                let msg = time::timeout(timeout, ServiceConnectionRecv(&conn))
                    .await
                    .map_err(|_| "timed out waiting for ProcessCreated".to_string())?
                    .map_err(|error| format!("cannot read ProcessCreated: {error}"))?
                    .ok_or_else(|| "vmux_service disconnected".to_string())?;
                match msg {
                    ServiceMessage::ProcessCreated {
                        process_id: id,
                        pid,
                    } if id == self.process_id => break pid,
                    ServiceMessage::ProcessCreateFailed {
                        process_id: id,
                        reason,
                    } if id == self.process_id => return Err(reason),
                    ServiceMessage::Error { message } => return Err(message),
                    _ => {}
                }
            };
            let _ = ServiceConnectionSend {
                connection: &conn,
                message: &ClientMessage::DetachProcess {
                    process_id: self.process_id,
                },
            }
            .await;
            let _ = ServiceConnectionSend {
                connection: &conn,
                message: &ClientMessage::ListProcesses,
            }
            .await;
            let _ = time::timeout(Duration::from_secs(2), ServiceConnectionRecv(&conn)).await;
            Ok(pid)
        })
    }
}

pub(super) struct MatchedDaemonProcess<'a>(pub(super) &'a ProcessInfo);

impl<'a> TryFrom<(&'a [ProcessInfo], &str)> for MatchedDaemonProcess<'a> {
    type Error = String;

    fn try_from((processes, query): (&'a [ProcessInfo], &str)) -> Result<Self, String> {
        let trimmed = query.trim();
        if trimmed.is_empty() {
            return Err("session target cannot be empty".to_string());
        }
        if let Ok(id) = trimmed.parse::<ProcessId>() {
            return processes
                .iter()
                .find(|proc| proc.id == id)
                .map(Self)
                .ok_or_else(|| format!("session not found: {trimmed}"));
        }
        if let Ok(pid) = trimmed.parse::<u32>()
            && let Some(found) = processes.iter().find(|proc| proc.pid == pid)
        {
            return Ok(Self(found));
        }
        let matches: Vec<&ProcessInfo> = processes
            .iter()
            .filter(|proc| proc.id.to_string().starts_with(trimmed))
            .collect();
        match matches.as_slice() {
            [single] => Ok(Self(single)),
            [] => Err(format!("session not found: {trimmed}")),
            _ => Err(format!("ambiguous session target: {trimmed}")),
        }
    }
}

pub(super) struct SessionListFormatter<'a> {
    pub(super) processes: &'a [ProcessInfo],
    pub(super) json_out: bool,
}

impl fmt::Display for SessionListFormatter<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.json_out {
            let rows: Vec<_> = self
                .processes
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
            return f.write_str(&serde_json::Value::Array(rows).to_string());
        }
        for (index, proc) in self.processes.iter().enumerate() {
            if index > 0 {
                f.write_str("\n")?;
            }
            write!(
                f,
                "{}\t{}\t{}x{}\t{}\t{}",
                proc.id, proc.pid, proc.cols, proc.rows, proc.shell, proc.cwd
            )?;
        }
        Ok(())
    }
}
