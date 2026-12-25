use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentPayload, AgentQueryResult, ClientMessage};
use vmux_ecs::service::ServiceRequest;

use crate::query::{
    ToolQueryHandled, ToolQueryMessage, ToolQueryRequest, ToolQueryRouteSet, ToolQueryRuntimePlugin,
};

pub struct ToolQueryPlugin<T>(PhantomData<fn() -> T>);

impl<T> Default for ToolQueryPlugin<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T> Plugin for ToolQueryPlugin<T>
where
    T: vmux_api::AgentRequestContract + serde::de::DeserializeOwned + Send + Sync,
{
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        app.add_plugins(ToolQueryRuntimePlugin);
        if !app
            .world()
            .contains_resource::<Messages<ToolQueryMessage<T>>>()
        {
            app.add_message::<ToolQueryMessage<T>>()
                .add_systems(Update, route_queries::<T>.in_set(ToolQueryRouteSet));
        }
    }
}

fn route_queries<T>(
    mut queries: MessageReader<ToolQueryRequest>,
    mut handled: MessageWriter<ToolQueryHandled>,
    mut routed: MessageWriter<ToolQueryMessage<T>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) where
    T: vmux_api::AgentRequestContract + serde::de::DeserializeOwned + Send + Sync,
{
    for request in queries.read() {
        match AgentPayload::<Option<T>>::try_from(&request.query) {
            Ok(AgentPayload(Some(payload))) => {
                handled.write(ToolQueryHandled(request.request_id));
                routed.write(ToolQueryMessage {
                    request_id: request.request_id,
                    payload,
                });
            }
            Ok(AgentPayload(None)) => {}
            Err(message) => {
                handled.write(ToolQueryHandled(request.request_id));
                service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                    AgentQueryResult::text(request.request_id, Err(message)),
                )));
            }
        }
    }
}
