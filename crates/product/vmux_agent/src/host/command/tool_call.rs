use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentRequestId, ClientMessage};
use vmux_ecs::{JsonArguments, ToolCallSet};
use vmux_tool::{
    CommandCall, CommandFallback, Invocation, QueryCall, QueryRequest, ToolDispatchError,
};
use vmux_transport::ServiceRequest;

use crate::host::event::{AgentRequestInput, AgentToolCallRequest, CommandOrigin};

use super::CommandSet;

pub(super) struct ToolCallPlugin;

impl Plugin for ToolCallPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ServiceRequest>()
            .add_observer(forward_commands)
            .add_observer(forward_queries)
            .add_observer(report_errors)
            .configure_sets(Update, ToolCallSet::Flush.before(CommandSet::Commands))
            .add_systems(
                Update,
                (intake_tool_calls, ApplyDeferred)
                    .chain()
                    .in_set(CommandSet::ToolCalls)
                    .before(ToolCallSet::Resolve),
            );
    }
}

#[derive(Component)]
struct PendingAgentToolCall {
    request_id: AgentRequestId,
    sid: String,
}

fn intake_tool_calls(
    mut commands: Commands,
    mut reader: PopulatedMessageReader<AgentToolCallRequest>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in reader.read() {
        let arguments = match serde_json::Value::try_from(&request.args)
            .map_err(|error| format!("invalid JSON arguments: {error}"))
            .and_then(JsonArguments::try_from)
        {
            Ok(arguments) => arguments,
            Err(message) => {
                service_requests.write(ServiceRequest(ClientMessage::AgentToolResult {
                    request_id: request.request_id,
                    content: message,
                    is_error: true,
                }));
                continue;
            }
        };
        commands.spawn((
            Name::new(request.name.clone()),
            arguments,
            Invocation,
            CommandFallback,
            PendingAgentToolCall {
                request_id: request.request_id,
                sid: request.sid.clone(),
            },
        ));
    }
}

fn forward_commands(
    trigger: On<Add<CommandCall>>,
    mut commands: Commands,
    calls: Query<(&PendingAgentToolCall, &CommandCall)>,
    mut request_writer: MessageWriter<AgentRequestInput>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let entity = trigger.event_target();
    let Ok((pending, result)) = calls.get(entity) else {
        return;
    };
    match &result.0 {
        Ok(request) => {
            request_writer.write(AgentRequestInput {
                request_id: pending.request_id,
                origin: CommandOrigin::Agent {
                    sid: Some(pending.sid.clone()),
                    anchor: None,
                },
                request: request.clone(),
            });
        }
        Err(message) => {
            service_requests.write(ServiceRequest(ClientMessage::AgentToolResult {
                request_id: pending.request_id,
                content: message.clone(),
                is_error: true,
            }));
        }
    }
    commands.entity(entity).try_despawn();
}

fn forward_queries(
    trigger: On<Add<QueryCall>>,
    mut commands: Commands,
    calls: Query<(&PendingAgentToolCall, &QueryCall)>,
    mut query_writer: MessageWriter<QueryRequest>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let entity = trigger.event_target();
    let Ok((pending, result)) = calls.get(entity) else {
        return;
    };
    match &result.0 {
        Ok(query) => {
            query_writer.write(QueryRequest {
                request_id: pending.request_id,
                query: query.clone(),
            });
        }
        Err(message) => {
            service_requests.write(ServiceRequest(ClientMessage::AgentToolResult {
                request_id: pending.request_id,
                content: message.clone(),
                is_error: true,
            }));
        }
    }
    commands.entity(entity).try_despawn();
}

fn report_errors(
    trigger: On<Add<ToolDispatchError>>,
    mut commands: Commands,
    calls: Query<(&PendingAgentToolCall, &ToolDispatchError)>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    let entity = trigger.event_target();
    let Ok((pending, error)) = calls.get(entity) else {
        return;
    };
    service_requests.write(ServiceRequest(ClientMessage::AgentToolResult {
        request_id: pending.request_id,
        content: error.0.clone(),
        is_error: true,
    }));
    commands.entity(entity).try_despawn();
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use vmux_api::json::JsonValue;
    use vmux_api::protocol::AgentRequest;
    use vmux_manifest::manifest::ManifestPlugin;
    use vmux_tool::{AddedTool, QueryCall, ToolInputPlugin, ToolRegistryPlugin};

    #[vmux_tool::input]
    #[derive(Component, Deserialize)]
    struct TestQueryInput {}

    struct TestFeature;

    impl TestFeature {
        const SOURCE: &'static str =
            r#"(tools: [(name: "test_query", description: "test", input_schema: (type: Object))])"#;
    }

    #[derive(Resource, Default)]
    struct CapturedAgentQueries(Vec<AgentRequest>);

    fn capture(
        mut requests: MessageReader<QueryRequest>,
        mut captured: ResMut<CapturedAgentQueries>,
    ) {
        for request in requests.read() {
            captured.0.push(request.query.clone());
        }
    }

    fn create_test_query(
        mut commands: Commands,
        requests: Query<Entity, AddedTool<TestQueryInput>>,
    ) {
        for request in &requests {
            commands.entity(request).insert(QueryCall(Ok(AgentRequest {
                id: "test_query@1".to_string(),
                body: Vec::new(),
            })));
        }
    }

    #[test]
    fn agent_tools_dispatch_through_the_owning_world() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            ManifestPlugin::<TestFeature>::from_source(TestFeature::SOURCE),
            ToolRegistryPlugin,
            ToolInputPlugin::<TestQueryInput>::default(),
        ))
        .add_message::<AgentToolCallRequest>()
        .add_message::<AgentRequestInput>()
        .add_message::<QueryRequest>()
        .init_resource::<CapturedAgentQueries>()
        .add_systems(
            Update,
            (
                create_test_query.in_set(ToolCallSet::Dispatch),
                capture.after(CommandSet::Commands),
            ),
        );
        app.add_plugins(ToolCallPlugin);
        app.update();

        app.world_mut()
            .resource_mut::<Messages<AgentToolCallRequest>>()
            .write(AgentToolCallRequest {
                request_id: AgentRequestId::default(),
                sid: "agent".to_string(),
                name: "test_query".to_string(),
                args: JsonValue::from(serde_json::json!({})),
            });
        app.update();

        let captured = app.world().resource::<CapturedAgentQueries>();
        assert_eq!(captured.0.len(), 1);
        assert_eq!(captured.0[0].id, "test_query@1");
    }
}
