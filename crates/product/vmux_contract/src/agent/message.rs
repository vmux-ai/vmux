use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, Message, MessageReader, MessageWriter, Resource};
use serde::de::DeserializeOwned;

use super::{
    AgentCommandResponse, AgentRequestApplySet, AgentRequestMessage, AgentRequestRoutePlugin,
};

#[derive(Resource)]
struct AgentMessageInstalled<T>(PhantomData<fn() -> T>);

#[vmux_ecs::phantom_default]
pub struct AgentRequestMessagePlugin<T>(PhantomData<fn() -> T>);

impl<T> Plugin for AgentRequestMessagePlugin<T>
where
    T: vmux_api::AgentRequestContract + DeserializeOwned + Message + Clone + Send + Sync,
{
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        app.add_plugins(AgentRequestRoutePlugin::<T>::default());
        if !app.world().contains_resource::<AgentMessageInstalled<T>>() {
            app.insert_resource(AgentMessageInstalled::<T>(PhantomData))
                .add_message::<T>()
                .add_systems(Update, forward_messages::<T>.in_set(AgentRequestApplySet));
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
        responses.write(AgentCommandResponse::from(request.reply));
    }
}
