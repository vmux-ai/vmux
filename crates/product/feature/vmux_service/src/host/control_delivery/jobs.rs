use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bevy_ecs::prelude::Component;
use vmux_api::control::{
    ControlHello, ControlReady, CredentialOffer, CredentialReply, CredentialWithdraw,
};
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_job::{Job, blocking::Lane};
use vmux_transport::SingleWorkerRuntime;
use vmux_transport::service::ServiceConnection;
use vmux_transport::service_peer::CodeRequirement;

pub(super) struct Connection {
    service: ServiceConnection,
    runtime: SingleWorkerRuntime,
}

impl Connection {
    fn exchange(
        &self,
        message: ClientMessage,
        timeout: Duration,
    ) -> Result<ServiceMessage, String> {
        self.runtime.block_on(async {
            tokio::time::timeout(timeout, async {
                self.service.send(&message).await?;
                self.service
                    .recv()
                    .await?
                    .ok_or_else(|| std::io::Error::other("Control service disconnected"))
            })
            .await
            .map_err(|_| "Control exchange timed out".to_string())?
            .map_err(|error| error.to_string())
        })
    }
}

#[derive(Clone, Component)]
#[component(immutable)]
pub(super) struct Connect {
    pub(super) socket: PathBuf,
    pub(super) requirement: CodeRequirement,
    pub(super) uid: u32,
    pub(super) timeout: Duration,
}

impl Job for Connect {
    type Output = Result<Arc<Connection>, String>;

    fn run(self) -> Self::Output {
        let runtime = SingleWorkerRuntime::new().map_err(|error| error.to_string())?;
        let service = runtime.block_on(async {
            tokio::time::timeout(
                self.timeout,
                ServiceConnection::connect_checked(&self.socket, &self.requirement, self.uid),
            )
            .await
            .map_err(|_| "Control connect timed out".to_string())?
            .map_err(|error| error.to_string())
        })?;
        Ok(Arc::new(Connection { service, runtime }))
    }

    fn lane(&self) -> Lane {
        Lane::Long
    }
}

#[derive(Clone, Component)]
#[component(immutable)]
pub(super) struct Hello {
    pub(super) connection: Arc<Connection>,
    pub(super) request: ControlHello,
    pub(super) timeout: Duration,
}

impl Job for Hello {
    type Output = Result<ControlReady, String>;

    fn run(self) -> Self::Output {
        match self.connection.exchange(
            ClientMessage::ControlHello(Box::new(self.request)),
            self.timeout,
        )? {
            ServiceMessage::ControlReady(reply) => Ok(reply),
            _ => Err("unexpected Control hello response".into()),
        }
    }

    fn lane(&self) -> Lane {
        Lane::Long
    }
}

#[derive(Clone, Component)]
#[component(immutable)]
pub(super) struct Offer {
    pub(super) connection: Arc<Connection>,
    pub(super) request: CredentialOffer,
    pub(super) timeout: Duration,
}

impl Job for Offer {
    type Output = Result<CredentialReply, String>;

    fn run(self) -> Self::Output {
        match self.connection.exchange(
            ClientMessage::CredentialOffer(Box::new(self.request)),
            self.timeout,
        )? {
            ServiceMessage::CredentialReply(reply) => Ok(reply),
            _ => Err("unexpected Control credential response".into()),
        }
    }

    fn lane(&self) -> Lane {
        Lane::Long
    }
}

#[derive(Clone, Component)]
#[component(immutable)]
pub(super) struct Withdraw {
    pub(super) connection: Arc<Connection>,
    pub(super) request: CredentialWithdraw,
    pub(super) timeout: Duration,
}

impl Job for Withdraw {
    type Output = Result<CredentialReply, String>;

    fn run(self) -> Self::Output {
        match self.connection.exchange(
            ClientMessage::CredentialWithdraw(Box::new(self.request)),
            self.timeout,
        )? {
            ServiceMessage::CredentialReply(reply) => Ok(reply),
            _ => Err("unexpected Control withdrawal response".into()),
        }
    }

    fn lane(&self) -> Lane {
        Lane::Long
    }
}
