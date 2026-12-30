use std::path::PathBuf;

use tokio::sync::{mpsc, oneshot};
use vmux_api::protocol::{ServiceMessage, SharedEvent, SharedFailure, SharedResponse};
use vmux_transport::service::RemoteDriverHandle;

use crate::acp::AcpSessions;
#[cfg(test)]
use crate::remote::Inbox;
use crate::remote::Received;

pub(crate) struct AuthenticateSession {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
    pub(crate) method_id: String,
}

pub(crate) struct SubscribeSession {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
}

pub(crate) struct SnapshotSession {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
}

pub(crate) struct AgentInfoSession {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
}

pub(crate) struct ConfigStateSession {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
}

pub(crate) struct StatusSession {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
}

pub(crate) struct RebindSessionCwd {
    pub(crate) sessions: AcpSessions,
    pub(crate) sid: String,
    pub(crate) cwd: PathBuf,
}

#[derive(Clone)]
pub struct AgentRemoteBridge {
    pub(crate) sessions: AcpSessions,
    pub(crate) requests: mpsc::UnboundedSender<Received>,
    pub(crate) wake: mpsc::UnboundedSender<()>,
}

#[cfg(test)]
impl AgentRemoteBridge {
    pub(crate) fn new(sessions: AcpSessions, wake: mpsc::UnboundedSender<()>) -> (Self, Inbox) {
        let (requests, receiver) = mpsc::unbounded_channel();
        (
            Self {
                sessions,
                requests,
                wake,
            },
            Inbox(receiver),
        )
    }
}

impl From<AgentRemoteBridge> for RemoteDriverHandle {
    fn from(bridge: AgentRemoteBridge) -> Self {
        let dispatch_requests = bridge.requests;
        let dispatch_wake = bridge.wake;
        let subscribe_sessions = bridge.sessions.clone();
        let resolve_sessions = bridge.sessions.clone();
        let snapshot_sessions = bridge.sessions;
        Self::new(
            move |request| {
                let requests = dispatch_requests.clone();
                let wake = dispatch_wake.clone();
                Box::pin(async move {
                    let (reply, receiver) = oneshot::channel();
                    if requests.send(Received { request, reply }).is_err() {
                        return SharedResponse::Failed(SharedFailure::NoDesktop);
                    }
                    let _ = wake.send(());
                    receiver
                        .await
                        .unwrap_or(SharedResponse::Failed(SharedFailure::NoDesktop))
                })
            },
            move |sid| {
                let sessions = subscribe_sessions.clone();
                Box::pin(async move { SubscribeSession { sessions, sid }.await })
            },
            move |sid, event| {
                let sessions = resolve_sessions.clone();
                Box::pin(async move {
                    match event {
                        SharedEvent::AcpAgentInfo { .. }
                        | SharedEvent::AcpWorkspaceChanged { .. } => {
                            let session = sessions.remote_session(sid).await?;
                            Some(SharedEvent::Session { session })
                        }
                        event => Some(event),
                    }
                })
            },
            move |sid| {
                let sessions = snapshot_sessions.clone();
                Box::pin(async move {
                    match (SnapshotSession { sessions, sid }).await? {
                        ServiceMessage::Shared(event) => Some(event),
                        _ => None,
                    }
                })
            },
        )
    }
}
