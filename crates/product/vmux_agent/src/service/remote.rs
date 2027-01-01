use tokio::sync::{mpsc, oneshot};
use vmux_acp::{FindSession, Sessions, SnapshotSession, SubscribeSession};
use vmux_api::protocol::{ServiceMessage, SharedEvent, SharedFailure, SharedResponse};
use vmux_transport::service::RemoteDriverHandle;

#[cfg(test)]
use crate::remote::Inbox;
use crate::remote::Received;

#[derive(Clone)]
pub struct AgentRemoteBridge {
    pub(crate) sessions: Sessions,
    pub(crate) requests: mpsc::UnboundedSender<Received>,
    pub(crate) wake: mpsc::UnboundedSender<()>,
}

#[cfg(test)]
impl AgentRemoteBridge {
    pub(crate) fn new(sessions: Sessions, wake: mpsc::UnboundedSender<()>) -> (Self, Inbox) {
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
        Self::from((
            move |request| {
                let requests = dispatch_requests.clone();
                let wake = dispatch_wake.clone();
                async move {
                    let (reply, receiver) = oneshot::channel();
                    if requests.send(Received { request, reply }).is_err() {
                        return SharedResponse::Failed(SharedFailure::NoDesktop);
                    }
                    let _ = wake.send(());
                    receiver
                        .await
                        .unwrap_or(SharedResponse::Failed(SharedFailure::NoDesktop))
                }
            },
            move |sid| {
                let sessions = subscribe_sessions.clone();
                async move { SubscribeSession { sessions, sid }.await }
            },
            move |sid, event| {
                let sessions = resolve_sessions.clone();
                async move {
                    match event {
                        SharedEvent::AcpAgentInfo { .. }
                        | SharedEvent::AcpWorkspaceChanged { .. } => {
                            let session = FindSession { sessions, sid }.await?;
                            Some(SharedEvent::Session { session })
                        }
                        event => Some(event),
                    }
                }
            },
            move |sid| {
                let sessions = snapshot_sessions.clone();
                async move {
                    match (SnapshotSession { sessions, sid }).await? {
                        ServiceMessage::Shared(event) => Some(event),
                        _ => None,
                    }
                }
            },
        ))
    }
}
