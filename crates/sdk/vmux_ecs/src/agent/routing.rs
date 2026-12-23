use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, Message, MessageReader, MessageWriter};
use vmux_api::protocol::{AgentCommandResult, AgentPayload};

use super::{
    AgentCommandResponse, AgentReply, AgentRequestDispatchPlugin, AgentRequestInput,
    AgentRequestReady, CommandOrigin,
};

#[derive(Message)]
pub struct AgentRequestMessage<T> {
    pub reply: AgentReply,
    pub origin: CommandOrigin,
    pub payload: T,
}

#[crate::system_set]
pub struct AgentRequestRouteSet;

#[crate::system_set]
pub struct AgentRequestPrerequisiteSet;

#[crate::system_set]
pub struct AgentRequestApplySet;

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct AgentRequestBlocked {
    pub anchor: vmux_api::ProcessId,
    pub reason: String,
}

pub trait AgentRequestAppExt {
    fn add_agent_request<T>(&mut self) -> &mut Self
    where
        T: vmux_api::AgentRequestContract + serde::de::DeserializeOwned + Send + Sync;

    fn add_agent_message<T>(&mut self) -> &mut Self
    where
        T: vmux_api::AgentRequestContract
            + serde::de::DeserializeOwned
            + Message
            + Clone
            + Send
            + Sync;
}

impl AgentRequestAppExt for App {
    fn add_agent_request<T>(&mut self) -> &mut Self
    where
        T: vmux_api::AgentRequestContract + serde::de::DeserializeOwned + Send + Sync,
    {
        if !self.is_plugin_added::<AgentRequestRoutePlugin<T>>() {
            self.add_plugins(AgentRequestRoutePlugin::<T>(std::marker::PhantomData));
        }
        self
    }

    fn add_agent_message<T>(&mut self) -> &mut Self
    where
        T: vmux_api::AgentRequestContract
            + serde::de::DeserializeOwned
            + Message
            + Clone
            + Send
            + Sync,
    {
        self.add_agent_request::<T>()
            .add_message::<T>()
            .add_systems(Update, forward_messages::<T>.in_set(AgentRequestApplySet))
    }
}

#[crate::phantom_default]
pub struct AgentRequestRoutePlugin<T>(std::marker::PhantomData<fn() -> T>);

impl<T> Plugin for AgentRequestRoutePlugin<T>
where
    T: vmux_api::AgentRequestContract + serde::de::DeserializeOwned + Send + Sync,
{
    fn build(&self, app: &mut App) {
        app.add_message::<AgentRequestInput>()
            .add_message::<AgentRequestMessage<T>>()
            .add_message::<AgentCommandResponse>()
            .add_message::<AgentRequestBlocked>()
            .configure_sets(
                Update,
                AgentRequestRouteSet.after(crate::service::ServiceMessageSet),
            )
            .configure_sets(
                Update,
                (
                    AgentRequestRouteSet,
                    AgentRequestPrerequisiteSet,
                    AgentRequestApplySet,
                )
                    .chain(),
            )
            .add_systems(Update, route_requests::<T>.in_set(AgentRequestRouteSet));
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<AgentRequestDispatchPlugin>(),
            "AgentRequestRoutePlugin requires vmux_ecs::agent::AgentRequestDispatchPlugin"
        );
    }
}

fn route_requests<T>(
    mut requests: MessageReader<AgentRequestReady>,
    mut routed: MessageWriter<AgentRequestMessage<T>>,
    mut responses: MessageWriter<AgentCommandResponse>,
) where
    T: vmux_api::AgentRequestContract + serde::de::DeserializeOwned + Send + Sync,
{
    for request in requests.read() {
        match AgentPayload::<Option<T>>::try_from(&request.0.request) {
            Ok(AgentPayload(Some(payload))) => {
                routed.write(AgentRequestMessage {
                    reply: AgentReply::new(request.request_id),
                    origin: request.origin.clone(),
                    payload,
                });
            }
            Ok(AgentPayload(None)) => {}
            Err(message) => {
                responses.write(
                    AgentReply::new(request.request_id)
                        .response(AgentCommandResult::Error(message)),
                );
            }
        }
    }
}

fn forward_messages<T>(
    mut requests: MessageReader<AgentRequestMessage<T>>,
    mut messages: MessageWriter<T>,
    mut responses: MessageWriter<AgentCommandResponse>,
) where
    T: Message + Clone,
{
    for request in requests.read() {
        messages.write(request.payload.clone());
        responses.write(request.reply.ok());
    }
}
