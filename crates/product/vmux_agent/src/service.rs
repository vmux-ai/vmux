use std::task::Waker;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use tokio::sync::{broadcast, mpsc};
use vmux_api::protocol::{AgentCommandResult, ServiceMessage};
use vmux_contract::service::{Operations, Protocols, Remote};
use vmux_process::RuntimeHandle;
use vmux_transport::service::{RemoteDriverHandle, ServiceProtocolHandle};
use vmux_transport::{Executor, Register, Wake};

use self::broker::AgentBroker;
use self::remote::AgentRemoteBridge;
use self::runtime::AcpService;
use crate::acp::{AcpSessionRuntime, AcpSessionWake, AcpSessions, AcpWake};
use crate::remote::Inbox;

pub(crate) mod broker;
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
            &RuntimeHandle,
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
        let waker = Waker::from(AcpWake(wake.0.clone()));
        let (sessions, receivers) = AcpSessions::open_with_waker(waker.clone());
        let runtime = (
            AcpSessionRuntime(executor.0.clone()),
            AcpSessionWake(waker),
            receivers,
        );
        let (outbound, _) = broadcast::channel(128);
        let broker = AgentBroker::from((
            outbound.clone(),
            Default::default(),
            Default::default(),
            Default::default(),
        ));
        let agent = AcpService {
            sessions,
            broker,
            processes: processes.0.clone(),
            outbound,
        };
        protocols.0.push(ServiceProtocolHandle::from(agent.clone()));
        let (requests, receiver) = mpsc::unbounded_channel();
        let driver = AgentRemoteBridge {
            sessions: agent.sessions.clone(),
            requests,
            wake: wake.0.clone(),
        };
        let inbox = Inbox(receiver);
        remote.0 = Some(RemoteDriverHandle::from(driver));
        commands.entity(entity).insert((agent, runtime, inbox));
    }
}
