use std::path::PathBuf;

use tokio::sync::{broadcast, oneshot};
use vmux_api::protocol::ServiceMessage;

use super::{
    AcpSessionAgentInfo, AcpSessionConfigRequest, AcpSessionStatusRequest, AcpSessions,
    AuthenticateAcpSession, RebindAcpSession, SnapshotAcpSession, SubscribeAcpSession,
};

impl AcpSessions {
    pub async fn authenticate(&self, sid: String, method_id: String) -> bool {
        let (response, receiver) = oneshot::channel();
        if vmux_ecs::channel::SpawnSenderOps(&self.auths)
            .send(AuthenticateAcpSession {
                sid,
                method_id,
                response: Some(response),
            })
            .is_err()
        {
            return false;
        }
        receiver.await.unwrap_or(false)
    }

    pub async fn subscribe(&self, sid: String) -> Option<broadcast::Receiver<ServiceMessage>> {
        let (response, receiver) = oneshot::channel();
        vmux_ecs::channel::SpawnSenderOps(&self.subscriptions)
            .send(SubscribeAcpSession {
                sid,
                response: Some(response),
            })
            .ok()?;
        receiver.await.ok().flatten()
    }

    pub async fn snapshot(&self, sid: String) -> Option<ServiceMessage> {
        let (response, receiver) = oneshot::channel();
        vmux_ecs::channel::SpawnSenderOps(&self.snapshots)
            .send(SnapshotAcpSession {
                sid,
                response: Some(response),
            })
            .ok()?;
        receiver.await.ok().flatten()
    }

    pub async fn agent_info(&self, sid: String) -> Option<ServiceMessage> {
        let (response, receiver) = oneshot::channel();
        vmux_ecs::channel::SpawnSenderOps(&self.agent_infos)
            .send(AcpSessionAgentInfo {
                sid,
                response: Some(response),
            })
            .ok()?;
        receiver.await.ok().flatten()
    }

    pub async fn config_state(&self, sid: String) -> Option<ServiceMessage> {
        let (response, receiver) = oneshot::channel();
        vmux_ecs::channel::SpawnSenderOps(&self.config_states)
            .send(AcpSessionConfigRequest {
                sid,
                response: Some(response),
            })
            .ok()?;
        receiver.await.ok().flatten()
    }

    pub async fn status(&self, sid: String) -> Vec<ServiceMessage> {
        let (response, receiver) = oneshot::channel();
        if vmux_ecs::channel::SpawnSenderOps(&self.statuses)
            .send(AcpSessionStatusRequest {
                sid,
                response: Some(response),
            })
            .is_err()
        {
            return Vec::new();
        }
        receiver.await.unwrap_or_default()
    }

    pub async fn rebind_cwd(&self, sid: String, cwd: PathBuf) -> Result<PathBuf, String> {
        let (response, receiver) = oneshot::channel();
        vmux_ecs::channel::SpawnSenderOps(&self.rebinds)
            .send(RebindAcpSession {
                sid,
                cwd,
                response: Some(response),
            })
            .map_err(|_| "ACP session runtime unavailable".to_string())?;
        receiver
            .await
            .map_err(|_| "ACP workspace rebind was cancelled".to_string())?
    }
}
