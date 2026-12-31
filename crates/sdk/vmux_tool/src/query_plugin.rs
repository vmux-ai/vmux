use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use serde::de::DeserializeOwned;
use vmux_api::protocol::{AgentPayload, AgentQueryResult, ClientMessage};
use vmux_transport::ServiceRequest;

use crate::query::{
    QueryHandled, QueryMessage, QueryRequest, ToolQueryRouteSet, ToolQueryRuntimePlugin,
};

pub struct ToolQueryPlugin<T>(PhantomData<fn() -> T>);

impl<T> Default for ToolQueryPlugin<T> {
    fn default() -> Self {
        Self(PhantomData)
    }
}

impl<T> Plugin for ToolQueryPlugin<T>
where
    T: vmux_api::AgentRequestContract + DeserializeOwned + Send + Sync,
{
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        app.add_plugins(ToolQueryRuntimePlugin);
        if !app.world().contains_resource::<Messages<QueryMessage<T>>>() {
            app.add_message::<QueryMessage<T>>()
                .add_systems(Update, route_queries::<T>.in_set(ToolQueryRouteSet));
        }
    }
}

fn route_queries<T>(
    mut queries: MessageReader<QueryRequest>,
    mut handled: MessageWriter<QueryHandled>,
    mut routed: MessageWriter<QueryMessage<T>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) where
    T: vmux_api::AgentRequestContract + DeserializeOwned + Send + Sync,
{
    for request in queries.read() {
        match AgentPayload::<Option<T>>::try_from(&request.query) {
            Ok(AgentPayload(Some(payload))) => {
                handled.write(QueryHandled(request.request_id));
                routed.write(QueryMessage {
                    request_id: request.request_id,
                    payload,
                });
            }
            Ok(AgentPayload(None)) => {}
            Err(message) => {
                handled.write(QueryHandled(request.request_id));
                service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                    AgentQueryResult::from((request.request_id, Err(message))),
                )));
            }
        }
    }
}
