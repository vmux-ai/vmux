use std::future::{Future, IntoFuture};
use std::path::PathBuf;
use std::pin::Pin;

use tokio::sync::{broadcast, oneshot};
use vmux_api::protocol::ServiceMessage;

use super::{
    AcpSessionAgentInfo, AcpSessionConfigQuery, AcpSessionStatusQuery, AuthenticateAcpSession,
    RebindAcpSession, Sessions, SnapshotAcpSession, SubscribeAcpSession,
};

pub struct AuthenticateSession {
    pub sessions: Sessions,
    pub sid: String,
    pub method_id: String,
}

impl IntoFuture for AuthenticateSession {
    type Output = bool;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            let req = AuthenticateAcpSession {
                sid: self.sid,
                method_id: self.method_id,
                response: Some(tx),
            };
            self.sessions.auths.send(req).is_ok() && rx.await.unwrap_or(false)
        })
    }
}

pub struct SubscribeSession {
    pub sessions: Sessions,
    pub sid: String,
}

impl IntoFuture for SubscribeSession {
    type Output = Option<broadcast::Receiver<ServiceMessage>>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            let msg = SubscribeAcpSession {
                sid: self.sid,
                response: Some(tx),
            };
            self.sessions.subscriptions.send(msg).ok()?;
            rx.await.ok().flatten()
        })
    }
}

pub struct SnapshotSession {
    pub sessions: Sessions,
    pub sid: String,
}

impl IntoFuture for SnapshotSession {
    type Output = Option<ServiceMessage>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            let msg = SnapshotAcpSession {
                sid: self.sid,
                response: Some(tx),
            };
            self.sessions.snapshots.send(msg).ok()?;
            rx.await.ok().flatten()
        })
    }
}

pub struct AgentInfoSession {
    pub sessions: Sessions,
    pub sid: String,
}

impl IntoFuture for AgentInfoSession {
    type Output = Option<ServiceMessage>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            let msg = AcpSessionAgentInfo {
                sid: self.sid,
                response: Some(tx),
            };
            self.sessions.agent_infos.send(msg).ok()?;
            rx.await.ok().flatten()
        })
    }
}

pub struct ConfigStateSession {
    pub sessions: Sessions,
    pub sid: String,
}

impl IntoFuture for ConfigStateSession {
    type Output = Option<ServiceMessage>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            let msg = AcpSessionConfigQuery {
                sid: self.sid,
                response: Some(tx),
            };
            self.sessions.config_states.send(msg).ok()?;
            rx.await.ok().flatten()
        })
    }
}

pub struct StatusSession {
    pub sessions: Sessions,
    pub sid: String,
}

impl IntoFuture for StatusSession {
    type Output = Vec<ServiceMessage>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            let msg = AcpSessionStatusQuery {
                sid: self.sid,
                response: Some(tx),
            };
            if self.sessions.statuses.send(msg).is_err() {
                return Vec::new();
            }
            rx.await.unwrap_or_default()
        })
    }
}

pub struct RebindSessionCwd {
    pub sessions: Sessions,
    pub sid: String,
    pub cwd: PathBuf,
}

impl IntoFuture for RebindSessionCwd {
    type Output = Result<PathBuf, String>;
    type IntoFuture = Pin<Box<dyn Future<Output = Self::Output> + Send>>;

    fn into_future(self) -> Self::IntoFuture {
        Box::pin(async move {
            let (tx, rx) = oneshot::channel();
            let msg = RebindAcpSession {
                sid: self.sid,
                cwd: self.cwd,
                response: Some(tx),
            };
            self.sessions
                .rebinds
                .send(msg)
                .map_err(|_| "ACP session runtime unavailable".to_string())?;
            rx.await
                .map_err(|_| "ACP workspace rebind was cancelled".to_string())?
        })
    }
}
