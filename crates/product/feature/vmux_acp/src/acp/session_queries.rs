use std::path::PathBuf;

use tokio::sync::{broadcast, oneshot};
use vmux_api::protocol::ServiceMessage;

use super::{
    AcpSessionAgentInfo, AcpSessionConfigQuery, AcpSessionStatusQuery, AcpSessions,
    AuthenticateAcpSession, RebindAcpSession, SnapshotAcpSession, SubscribeAcpSession,
};

impl AcpSessions {
    pub async fn authenticate(&self, sid: String, method_id: String) -> bool {
        let (tx, rx) = oneshot::channel();
        let response = Some(tx);
        let req = AuthenticateAcpSession {
            sid,
            method_id,
            response,
        };
        self.auths.send(req).is_ok() && rx.await.unwrap_or(false)
    }

    pub async fn subscribe(&self, sid: String) -> Option<broadcast::Receiver<ServiceMessage>> {
        let (tx, rx) = oneshot::channel();
        let msg = SubscribeAcpSession {
            sid,
            response: Some(tx),
        };
        self.subscriptions.send(msg).ok()?;
        rx.await.ok().flatten()
    }

    pub async fn snapshot(&self, sid: String) -> Option<ServiceMessage> {
        let (tx, rx) = oneshot::channel();
        let msg = SnapshotAcpSession {
            sid,
            response: Some(tx),
        };
        self.snapshots.send(msg).ok()?;
        rx.await.ok().flatten()
    }

    pub async fn agent_info(&self, sid: String) -> Option<ServiceMessage> {
        let (tx, rx) = oneshot::channel();
        let msg = AcpSessionAgentInfo {
            sid,
            response: Some(tx),
        };
        self.agent_infos.send(msg).ok()?;
        rx.await.ok().flatten()
    }

    pub async fn config_state(&self, sid: String) -> Option<ServiceMessage> {
        let (tx, rx) = oneshot::channel();
        let msg = AcpSessionConfigQuery {
            sid,
            response: Some(tx),
        };
        self.config_states.send(msg).ok()?;
        rx.await.ok().flatten()
    }

    pub async fn status(&self, sid: String) -> Vec<ServiceMessage> {
        let (tx, rx) = oneshot::channel();
        let msg = AcpSessionStatusQuery {
            sid,
            response: Some(tx),
        };
        if self.statuses.send(msg).is_err() {
            return Vec::new();
        }
        rx.await.unwrap_or_default()
    }

    pub async fn rebind_cwd(&self, sid: String, cwd: PathBuf) -> Result<PathBuf, String> {
        let (tx, rx) = oneshot::channel();
        let msg = RebindAcpSession {
            sid,
            cwd,
            response: Some(tx),
        };
        self.rebinds
            .send(msg)
            .map_err(|_| "ACP session runtime unavailable".to_string())?;
        rx.await
            .map_err(|_| "ACP workspace rebind was cancelled".to_string())?
    }
}
