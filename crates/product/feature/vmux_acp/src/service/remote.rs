use tokio::sync::{mpsc, oneshot};
use vmux_api::protocol::{ServiceMessage, SharedEvent, SharedFailure, SharedResponse};
use vmux_transport::service::RemoteDriverHandle;

use crate::acp::AcpSessions;
use crate::remote::{Inbox, Received};

#[derive(Clone)]
pub struct AgentRemoteBridge {
    sessions: AcpSessions,
    requests: mpsc::UnboundedSender<Received>,
    wake: mpsc::UnboundedSender<()>,
}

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
                Box::pin(async move { sessions.subscribe(sid).await })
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
                    match sessions.snapshot(sid).await? {
                        ServiceMessage::Shared(event) => Some(event),
                        _ => None,
                    }
                })
            },
        )
    }
}
