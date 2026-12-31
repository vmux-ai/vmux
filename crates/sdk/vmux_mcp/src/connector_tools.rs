use bevy_app::prelude::*;
use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use serde::Deserialize;
use serde_json::{Value, json};
use vmux_api::protocol::{
    AgentPayload, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage, JsonValue,
};
use vmux_ecs::{JobWake, ProcessAnchor, ProcessId, TaskPoll};
use vmux_manifest::manifest::ManifestPlugin;
use vmux_profile::McpCredentials;
use vmux_transport::ServiceRequest;

use vmux_tool::{
    AddedTool, ConnectorAccess, QueryCall, QueryMessage, ToolDispatchSet, ToolInputPlugin,
    ToolQueryPlugin, ToolQueryRouteSet,
};

use crate::connector_remote::{
    ConnectorRemote, ConnectorToolCall, ConnectorToolList, ConnectorToolOutput,
};

pub struct ConnectorToolPlugin;

impl Plugin for ConnectorToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            ToolInputPlugin::<ConnectorToolsTool>::default(),
            ToolInputPlugin::<ConnectorCallTool>::default(),
            ToolQueryPlugin::<AgentConnectorTools>::default(),
            ToolQueryPlugin::<AgentConnectorCall>::default(),
        ))
        .add_systems(Update, (tools, call).in_set(ToolDispatchSet))
        .add_systems(Update, (list, invoke).after(ToolQueryRouteSet))
        .add_systems(Update, finish);
    }
}

#[vmux_api::agent]
struct AgentConnectorTools {
    anchor: ProcessId,
    connector: Option<String>,
}

#[vmux_api::agent]
struct AgentConnectorCall {
    anchor: ProcessId,
    connector: String,
    name: String,
    arguments: JsonValue,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectorToolsTool {
    #[serde(default)]
    connector: Option<String>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConnectorCallTool {
    connector: String,
    name: String,
    arguments: Value,
}

fn tools(
    requests: Query<
        (Entity, Option<&ProcessAnchor>, &ConnectorToolsTool),
        AddedTool<ConnectorToolsTool>,
    >,
    mut commands: Commands,
) {
    for (entity, anchor, input) in &requests {
        let request = ProcessAnchor::required(anchor, "connector_tools")
            .map_err(|error| error.to_string())
            .and_then(|anchor| {
                AgentRequest::try_from(AgentPayload(&AgentConnectorTools {
                    anchor,
                    connector: input.connector.clone(),
                }))
            });
        commands.entity(entity).insert(QueryCall(request));
    }
}

fn call(
    requests: Query<
        (Entity, Option<&ProcessAnchor>, &ConnectorCallTool),
        AddedTool<ConnectorCallTool>,
    >,
    mut commands: Commands,
) {
    for (entity, anchor, input) in &requests {
        let request = ProcessAnchor::required(anchor, "connector_call")
            .map_err(|error| error.to_string())
            .and_then(|anchor| {
                if !input.arguments.is_object() || input.name.trim().is_empty() {
                    return Err(
                        "connector_call requires a tool name and object arguments".to_string()
                    );
                }
                AgentRequest::try_from(AgentPayload(&AgentConnectorCall {
                    anchor,
                    connector: input.connector.clone(),
                    name: input.name.clone(),
                    arguments: JsonValue::from(input.arguments.clone()),
                }))
            });
        commands.entity(entity).insert(QueryCall(request));
    }
}

#[derive(Component)]
struct RequestTask {
    request_id: AgentRequestId,
    task: Task<Result<String, String>>,
}

fn list(
    mut requests: PopulatedMessageReader<QueryMessage<AgentConnectorTools>>,
    contexts: Query<(&ProcessId, &ConnectorAccess)>,
    credentials: Query<&McpCredentials>,
    proxy: Option<Res<bevy_winit::EventLoopProxyWrapper>>,
    mut replies: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let access = contexts
            .iter()
            .find(|(anchor, _)| **anchor == request.payload.anchor)
            .map(|(_, access)| access.clone());
        let Some(access) = access else {
            replies.write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::from((
                    request.request_id,
                    Err("Conversation connector context is unavailable".to_string()),
                )),
            )));
            continue;
        };
        let Some(id) = &request.payload.connector else {
            replies.write(ServiceRequest(ClientMessage::AgentQueryResult(
                AgentQueryResult::from((
                    request.request_id,
                    Ok(json!({"connectors": access.0}).to_string()),
                )),
            )));
            continue;
        };
        let result = if access.0.iter().any(|selected| selected == id) {
            credentials
                .single()
                .cloned()
                .map_err(|_| "Profile credentials are unavailable".to_string())
        } else {
            Err(format!(
                "Select {id} with /connectors in this conversation first"
            ))
        };
        let credentials = match result {
            Ok(credentials) => credentials,
            Err(error) => {
                replies.write(ServiceRequest(ClientMessage::AgentQueryResult(
                    AgentQueryResult::from((request.request_id, Err(error))),
                )));
                continue;
            }
        };
        let id = id.clone();
        let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
        commands.spawn(RequestTask {
            request_id: request.request_id,
            task: IoTaskPool::get().spawn(async move {
                let result = ConnectorToolList::try_from(ConnectorRemote { id, credentials })
                    .map(|value| value.0.to_string());
                if let Some(wake) = wake {
                    let _ = wake.send_event(bevy_winit::WinitUserEvent::WakeUp);
                }
                result
            }),
        });
    }
}

fn invoke(
    mut requests: PopulatedMessageReader<QueryMessage<AgentConnectorCall>>,
    contexts: Query<(&ProcessId, &ConnectorAccess)>,
    credentials: Query<&McpCredentials>,
    proxy: Option<Res<bevy_winit::EventLoopProxyWrapper>>,
    mut replies: MessageWriter<ServiceRequest>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let result = contexts
            .iter()
            .find(|(anchor, _)| **anchor == request.payload.anchor)
            .ok_or_else(|| "Conversation connector context is unavailable".to_string())
            .and_then(|(_, access)| {
                if access
                    .0
                    .iter()
                    .any(|selected| selected == &request.payload.connector)
                {
                    Ok(())
                } else {
                    Err(format!(
                        "Select {} with /connectors in this conversation first",
                        request.payload.connector
                    ))
                }
            })
            .and_then(|()| {
                credentials
                    .single()
                    .cloned()
                    .map_err(|_| "Profile credentials are unavailable".to_string())
            });
        let credentials = match result {
            Ok(credentials) => credentials,
            Err(error) => {
                replies.write(ServiceRequest(ClientMessage::AgentQueryResult(
                    AgentQueryResult::from((request.request_id, Err(error))),
                )));
                continue;
            }
        };
        let id = request.payload.connector.clone();
        let name = request.payload.name.clone();
        let arguments =
            Value::try_from(&request.payload.arguments).map_err(|error| error.to_string());
        let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
        commands.spawn(RequestTask {
            request_id: request.request_id,
            task: IoTaskPool::get().spawn(async move {
                let result = (|| {
                    let arguments = arguments?;
                    if !arguments.is_object() || name.trim().is_empty() {
                        return Err(
                            "connector_call requires a tool name and object arguments".to_string()
                        );
                    }
                    ConnectorToolOutput::try_from(ConnectorToolCall {
                        remote: ConnectorRemote { id, credentials },
                        name: &name,
                        arguments,
                    })
                    .map(|value| value.0.to_string())
                })();
                if let Some(wake) = wake {
                    let _ = wake.send_event(bevy_winit::WinitUserEvent::WakeUp);
                }
                result
            }),
        });
    }
}

fn finish(
    mut tasks: Populated<(Entity, &mut RequestTask)>,
    mut replies: MessageWriter<ServiceRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task) in &mut tasks {
        let Some(result) = poll.poll(&mut task.task) else {
            continue;
        };
        replies.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::from((task.request_id, result)),
        )));
        commands.entity(entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connector_queries_reject_accounts_not_selected_by_the_calling_conversation() {
        let mut app = App::new();
        app.add_plugins(ConnectorToolPlugin);
        let anchor = ProcessId::default();
        app.world_mut()
            .spawn((anchor, ConnectorAccess(vec!["linear".into()])));
        for id in [None, Some("github".to_string())] {
            app.world_mut().write_message(vmux_tool::QueryRequest {
                request_id: AgentRequestId::default(),
                query: AgentRequest::try_from(AgentPayload(&AgentConnectorTools {
                    anchor,
                    connector: id,
                }))
                .unwrap(),
            });
        }
        app.update();
        let replies: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .collect();
        assert_eq!(replies.len(), 2);
        let mut success = 0;
        let mut refused = 0;
        for reply in replies {
            let ClientMessage::AgentQueryResult(result) = reply.0 else {
                panic!("unexpected response");
            };
            if result.is_error {
                assert!(result.content.contains("Select github"));
                refused += 1;
            } else {
                assert_eq!(
                    serde_json::from_str::<Value>(&result.content).unwrap(),
                    json!({"connectors": ["linear"]})
                );
                success += 1;
            }
        }
        assert_eq!((success, refused), (1, 1));
    }
}
