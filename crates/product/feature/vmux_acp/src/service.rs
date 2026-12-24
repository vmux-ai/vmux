use std::sync::Arc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, ServiceMessage};
use vmux_ecs::service::{Executor, Operations, Protocols, Register, Remote, Wake};
use vmux_process::ProcessRuntimeHandle;

use self::remote::AgentRemoteBridge;
use self::runtime::AcpService;

mod broker;
mod catalog;
mod connection;
mod forwarders;
pub(crate) mod remote;
pub(crate) mod runtime;
pub(crate) mod task;

pub(crate) struct AgentContent {
    pub(crate) content: String,
    pub(crate) is_error: bool,
}

impl From<AgentCommandResult> for AgentContent {
    fn from(result: AgentCommandResult) -> Self {
        match result {
            AgentCommandResult::Ok => Self {
                content: "ok".to_string(),
                is_error: false,
            },
            AgentCommandResult::Text(content) => Self {
                content,
                is_error: false,
            },
            AgentCommandResult::Error(content) => Self {
                content,
                is_error: true,
            },
        }
    }
}

impl TryFrom<ServiceMessage> for AgentContent {
    type Error = ();

    fn try_from(message: ServiceMessage) -> Result<Self, Self::Error> {
        let ServiceMessage::AgentQueryResult(result) = message else {
            return Err(());
        };
        Ok(Self {
            content: result.content,
            is_error: result.is_error,
        })
    }
}

pub struct AcpServicePlugin;

impl Plugin for AcpServicePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            crate::acp::AcpRuntimePlugin,
            crate::remote::RemoteRequestPlugin,
        ))
        .add_systems(Update, (register, ApplyDeferred).chain().in_set(Register));
    }
}

fn register(
    mut servers: Query<
        (
            Entity,
            &Executor,
            &Wake,
            &ProcessRuntimeHandle,
            &Operations,
            &mut Protocols,
            &mut Remote,
        ),
        Without<AcpService>,
    >,
    mut commands: Commands,
) {
    for (entity, executor, wake, processes, _operations, mut protocols, mut remote) in &mut servers
    {
        let (agent, runtime) =
            AcpService::new(executor.0.clone(), wake.0.clone(), processes.0.clone());
        protocols
            .0
            .push(vmux_transport::service::ServiceProtocolHandle(Arc::new(
                agent.clone(),
            )));
        let (driver, inbox) = AgentRemoteBridge::new(agent.sessions.clone(), wake.0.clone());
        remote.0 = Some(vmux_transport::service::RemoteDriverHandle(Arc::new(
            driver,
        )));
        commands.entity(entity).insert((agent, runtime, inbox));
    }
}
