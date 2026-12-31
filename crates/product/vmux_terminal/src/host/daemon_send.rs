use std::future::{Future, IntoFuture};
use std::pin::Pin;
use std::time::Duration;

use serde_json::{Value, json};
use tokio::time;
use vmux_api::protocol::{
    AgentCommandResult, AgentPayload, AgentRequest, AgentRequestId, ClientMessage, ProcessId,
    ProcessInfo, ServiceMessage,
};
use vmux_profile::ServicePaths;
use vmux_transport::service::{ServiceConnect, ServiceConnectionRecv, ServiceConnectionSend};

use super::AgentTerminalSend;

pub(super) struct DaemonTerminalSend {
    pub(super) bytes: Vec<u8>,
    pub(super) terminal: Option<String>,
    pub(super) target: Option<String>,
    pub(super) daemon_query: String,
    pub(super) anchor: Option<ProcessId>,
    pub(super) profile: Option<String>,
}

impl IntoFuture for DaemonTerminalSend {
    type Output = Result<Value, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let text = match DesktopTerminalSend(&self).await {
                Ok(text) => text,
                Err(desktop_err) => {
                    ServiceDaemonSend {
                        send: self,
                        desktop_err,
                    }
                    .await?
                }
            };
            Ok(json!({ "content": [{ "type": "text", "text": text }] }))
        })
    }
}

struct DesktopTerminalSend<'a>(&'a DaemonTerminalSend);

impl<'a> IntoFuture for DesktopTerminalSend<'a> {
    type Output = Result<String, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send + 'a>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let send = self.0;
            let text = String::from_utf8(send.bytes.clone()).unwrap_or_default();
            let request = AgentRequest::try_from(AgentPayload(&AgentTerminalSend {
                text,
                terminal: send.terminal.clone(),
                target: send.target.clone(),
                raw_bytes: Some(send.bytes.clone()),
            }))?;
            let request_id = AgentRequestId::default();
            let timeout = Duration::from_secs(65);
            let socket = ServicePaths::from(send.profile.as_deref()).socket();
            let conn = time::timeout(timeout, ServiceConnect(&socket))
                .await
                .map_err(|_| "timed out connecting to vmux_service".to_string())?
                .map_err(|error| format!("cannot connect to vmux_service: {error}"))?;
            time::timeout(
                timeout,
                ServiceConnectionSend {
                    connection: &conn,
                    message: &ClientMessage::AgentRequest {
                        request_id,
                        anchor: send.anchor,
                        request,
                    },
                },
            )
            .await
            .map_err(|_| "timed out sending agent command".to_string())?
            .map_err(|error| format!("cannot send agent command: {error}"))?;
            loop {
                let msg = time::timeout(timeout, ServiceConnectionRecv(&conn))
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
        })
    }
}

struct ServiceDaemonSend {
    send: DaemonTerminalSend,
    desktop_err: String,
}

impl IntoFuture for ServiceDaemonSend {
    type Output = Result<String, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let desktop_err = self.desktop_err;
            let timeout = Duration::from_secs(15);
            let socket = ServicePaths::from(self.send.profile.as_deref()).socket();
            let conn = time::timeout(timeout, ServiceConnect(&socket))
                .await
                .map_err(|_| desktop_err.clone())?
                .map_err(|_| desktop_err.clone())?;
            time::timeout(
                timeout,
                ServiceConnectionSend {
                    connection: &conn,
                    message: &ClientMessage::ListProcesses,
                },
            )
            .await
            .map_err(|_| desktop_err.clone())?
            .map_err(|_| desktop_err.clone())?;
            let processes = loop {
                let msg = time::timeout(timeout, ServiceConnectionRecv(&conn))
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
            let trimmed = self.send.daemon_query.trim();
            let found = if trimmed.is_empty() {
                None
            } else if let Ok(id) = trimmed.parse::<ProcessId>() {
                processes.iter().find(|proc| proc.id == id)
            } else if let Ok(pid) = trimmed.parse::<u32>()
                && let Some(found) = processes.iter().find(|proc| proc.pid == pid)
            {
                Some(found)
            } else {
                let matches: Vec<&ProcessInfo> = processes
                    .iter()
                    .filter(|proc| proc.id.to_string().starts_with(trimmed))
                    .collect();
                match matches.as_slice() {
                    [single] => Some(*single),
                    _ => None,
                }
            };
            let Some(process) = found else {
                return Err(desktop_err);
            };
            ServiceConnectionSend {
                connection: &conn,
                message: &ClientMessage::ProcessInput {
                    process_id: process.id,
                    data: self.send.bytes,
                },
            }
            .await
            .map_err(|error| format!("cannot send ProcessInput: {error}"))?;
            let _ = ServiceConnectionSend {
                connection: &conn,
                message: &ClientMessage::ListProcesses,
            }
            .await;
            let _ = time::timeout(Duration::from_secs(2), ServiceConnectionRecv(&conn)).await;
            Ok("ok".to_string())
        })
    }
}
