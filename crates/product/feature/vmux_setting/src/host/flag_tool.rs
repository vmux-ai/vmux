use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::common_conditions::{any_with_component, on_message};
use serde::Deserialize;
use serde_json::Value;
use vmux_api::protocol::{
    AgentPayload, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage, JsonValue,
};
use vmux_ecs::ToolCallSet;
use vmux_ecs::service::ServiceRequest;
use vmux_flag::{
    ClearLocalFlagOverrideRequest, FlagDefinition, FlagEnvOverrides, FlagIndex, FlagKey, FlagSet,
    FlagState, FlagType, FlagValue, SetLocalFlagOverrideRequest,
};
use vmux_tool::{
    AddedTool, ToolInputPlugin, ToolQuery, ToolQueryMessage, ToolQueryPlugin, ToolQueryRouteSet,
};

use crate::state::FlagRowSnapshot;

pub struct FlagToolPlugin;

impl Plugin for FlagToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ToolInputPlugin::<FlagsListTool>::default(),
            ToolInputPlugin::<FlagsSetTool>::default(),
            ToolInputPlugin::<FlagsResetTool>::default(),
            ToolQueryPlugin::<AgentFlagsList>::default(),
            ToolQueryPlugin::<AgentFlagsSet>::default(),
            ToolQueryPlugin::<AgentFlagsReset>::default(),
        ))
        .add_systems(
            Update,
            (
                dispatch_list
                    .pipe(apply_queries)
                    .run_if(any_with_component::<FlagsListTool>),
                dispatch_set
                    .pipe(apply_queries)
                    .run_if(any_with_component::<FlagsSetTool>),
                dispatch_reset
                    .pipe(apply_queries)
                    .run_if(any_with_component::<FlagsResetTool>),
            )
                .in_set(ToolCallSet::Dispatch),
        )
        .add_systems(
            Update,
            (
                handle_set
                    .pipe(send_query_results)
                    .run_if(on_message::<ToolQueryMessage<AgentFlagsSet>>),
                handle_reset
                    .pipe(send_query_results)
                    .run_if(on_message::<ToolQueryMessage<AgentFlagsReset>>),
            )
                .after(ToolQueryRouteSet)
                .before(FlagSet::Register),
        )
        .add_systems(
            PostUpdate,
            (
                answer_list
                    .pipe(send_query_results)
                    .run_if(on_message::<ToolQueryMessage<AgentFlagsList>>),
                finish_pending_replies
                    .pipe(send_query_results)
                    .run_if(any_with_component::<PendingFlagToolReply>),
            ),
        );
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct FlagsListTool {}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct FlagsSetTool {
    key: String,
    value: Value,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct FlagsResetTool {
    key: String,
}

#[vmux_api::agent(Copy, Eq)]
struct AgentFlagsList;

#[vmux_api::agent(Eq)]
struct AgentFlagsSet {
    key: String,
    value: JsonValue,
}

#[vmux_api::agent(Eq)]
struct AgentFlagsReset {
    key: String,
}

#[derive(Component)]
struct PendingFlagToolReply {
    request_id: AgentRequestId,
    key: String,
}

fn dispatch_list(
    calls: Query<Entity, AddedTool<FlagsListTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for entity in &calls {
        outcomes.push((
            entity,
            AgentRequest::try_from(AgentPayload(&AgentFlagsList)),
        ));
    }
    outcomes
}

fn dispatch_set(
    calls: Query<(Entity, &FlagsSetTool), AddedTool<FlagsSetTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &calls {
        let payload = AgentFlagsSet {
            key: args.key.clone(),
            value: JsonValue::from(args.value.clone()),
        };
        outcomes.push((entity, AgentRequest::try_from(AgentPayload(&payload))));
    }
    outcomes
}

fn dispatch_reset(
    calls: Query<(Entity, &FlagsResetTool), AddedTool<FlagsResetTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &calls {
        let payload = AgentFlagsReset {
            key: args.key.clone(),
        };
        outcomes.push((entity, AgentRequest::try_from(AgentPayload(&payload))));
    }
    outcomes
}

fn apply_queries(
    In(outcomes): In<Vec<(Entity, Result<AgentRequest, String>)>>,
    mut commands: Commands,
) {
    for (entity, query) in outcomes {
        commands.entity(entity).insert(ToolQuery(query));
    }
}

fn handle_set(
    mut queries: MessageReader<ToolQueryMessage<AgentFlagsSet>>,
    index: Option<Res<FlagIndex>>,
    env: Option<Res<FlagEnvOverrides>>,
    definitions: Query<&FlagDefinition>,
    mut set_requests: Option<ResMut<Messages<SetLocalFlagOverrideRequest>>>,
    mut commands: Commands,
) -> Vec<(AgentRequestId, Result<String, String>)> {
    let mut immediate = Vec::new();
    for query in queries.read() {
        let key = query.payload.key.trim();
        let flag_key = FlagKey::from(key);
        if !flag_key.is_valid() {
            let msg = format!("invalid feature flag key `{key}`");
            let err = serde_json::json!({"code": "invalid_key", "key": key, "message": msg});
            immediate.push((query.request_id, Err(err.to_string())));
            continue;
        }
        let (Some(index), Some(requests)) = (index.as_deref(), set_requests.as_mut()) else {
            let err = serde_json::json!({"code": "unavailable", "key": key, "message": "feature flags unavailable"});
            immediate.push((query.request_id, Err(err.to_string())));
            continue;
        };
        let Some(definition) = index
            .0
            .get(key)
            .copied()
            .and_then(|entity| definitions.get(entity).ok())
        else {
            let msg = format!("unknown feature flag `{key}`");
            let err = serde_json::json!({"code": "unknown_flag", "key": key, "message": msg});
            immediate.push((query.request_id, Err(err.to_string())));
            continue;
        };
        if env.as_deref().is_some_and(|env| env.0.contains_key(key)) {
            let msg = format!("feature flag `{key}` is locked by VMUX_FLAG environment override");
            let err = serde_json::json!({"code": "env_locked", "key": key, "message": msg});
            immediate.push((query.request_id, Err(err.to_string())));
            continue;
        }
        let expected = FlagType::from(&definition.default);
        let parsed = match Value::try_from(&query.payload.value) {
            Ok(Value::Bool(flag)) => Ok(FlagValue::Bool(flag)),
            Ok(Value::Number(number)) => number.as_i64().map(FlagValue::Int).ok_or(FlagType::Float),
            Ok(Value::String(text)) => Ok(FlagValue::String(text)),
            Ok(Value::Null | Value::Array(_) | Value::Object(_)) | Err(_) => Err(FlagType::Json),
        };
        let value = match parsed {
            Ok(value) if FlagType::from(&value) == expected => value,
            Ok(value) => {
                let actual = FlagType::from(&value);
                let msg = format!(
                    "type mismatch for feature flag `{key}`: expected {expected}, got {actual}"
                );
                let err = serde_json::json!({"code": "type_mismatch", "key": key, "expected": expected, "actual": actual, "message": msg});
                immediate.push((query.request_id, Err(err.to_string())));
                continue;
            }
            Err(actual) => {
                let msg = format!(
                    "type mismatch for feature flag `{key}`: expected {expected}, got {actual}"
                );
                let err = serde_json::json!({"code": "type_mismatch", "key": key, "expected": expected, "actual": actual, "message": msg});
                immediate.push((query.request_id, Err(err.to_string())));
                continue;
            }
        };
        requests.write(SetLocalFlagOverrideRequest {
            key: flag_key,
            value,
        });
        commands.spawn(PendingFlagToolReply {
            request_id: query.request_id,
            key: key.to_string(),
        });
    }
    immediate
}

fn handle_reset(
    mut queries: MessageReader<ToolQueryMessage<AgentFlagsReset>>,
    index: Option<Res<FlagIndex>>,
    env: Option<Res<FlagEnvOverrides>>,
    mut clear_requests: Option<ResMut<Messages<ClearLocalFlagOverrideRequest>>>,
    mut commands: Commands,
) -> Vec<(AgentRequestId, Result<String, String>)> {
    let mut immediate = Vec::new();
    for query in queries.read() {
        let key = query.payload.key.trim();
        let flag_key = FlagKey::from(key);
        if !flag_key.is_valid() {
            let error = serde_json::json!({
                "code": "invalid_key",
                "key": key,
                "message": format!("invalid feature flag key `{key}`"),
            })
            .to_string();
            immediate.push((query.request_id, Err(error)));
            continue;
        }
        let Some(index) = index.as_deref() else {
            let error = serde_json::json!({
                "code": "unavailable",
                "key": key,
                "message": "feature flags unavailable",
            })
            .to_string();
            immediate.push((query.request_id, Err(error)));
            continue;
        };
        if !index.0.contains_key(key) {
            let error = serde_json::json!({
                "code": "unknown_flag",
                "key": key,
                "message": format!("unknown feature flag `{key}`"),
            })
            .to_string();
            immediate.push((query.request_id, Err(error)));
            continue;
        }
        if env.as_deref().is_some_and(|env| env.0.contains_key(key)) {
            let error = serde_json::json!({
                "code": "env_locked",
                "key": key,
                "message": format!("feature flag `{key}` is locked by VMUX_FLAG environment override"),
            })
            .to_string();
            immediate.push((query.request_id, Err(error)));
            continue;
        }
        let Some(requests) = clear_requests.as_mut() else {
            let error = serde_json::json!({
                "code": "unavailable",
                "key": key,
                "message": "feature flags unavailable",
            })
            .to_string();
            immediate.push((query.request_id, Err(error)));
            continue;
        };
        requests.write(ClearLocalFlagOverrideRequest { key: flag_key });
        commands.spawn(PendingFlagToolReply {
            request_id: query.request_id,
            key: key.to_string(),
        });
    }
    immediate
}

fn answer_list(
    mut queries: MessageReader<ToolQueryMessage<AgentFlagsList>>,
    index: Option<Res<FlagIndex>>,
    env: Option<Res<FlagEnvOverrides>>,
    flags: Query<(&FlagDefinition, &FlagState)>,
) -> Vec<(AgentRequestId, Result<String, String>)> {
    let mut replies = Vec::new();
    for query in queries.read() {
        let result = if index.is_none() {
            Err(serde_json::json!({
                "code": "unavailable",
                "message": "feature flags unavailable",
            })
            .to_string())
        } else {
            let mut rows = Vec::new();
            for (definition, state) in &flags {
                let locked_by_env = env
                    .as_deref()
                    .is_some_and(|env| env.0.contains_key(&definition.key.0));
                rows.push(FlagRowSnapshot::from((definition, state, locked_by_env)));
            }
            rows.sort_by(|left, right| left.key.cmp(&right.key));
            serde_json::to_string(&serde_json::json!({ "flags": rows }))
                .map_err(|error| error.to_string())
        };
        replies.push((query.request_id, result));
    }
    replies
}

fn finish_pending_replies(
    pending: Query<(Entity, &PendingFlagToolReply)>,
    index: Option<Res<FlagIndex>>,
    env: Option<Res<FlagEnvOverrides>>,
    flags: Query<(&FlagDefinition, &FlagState)>,
    mut commands: Commands,
) -> Vec<(AgentRequestId, Result<String, String>)> {
    let mut replies = Vec::new();
    for (entity, reply) in &pending {
        let result = match index
            .as_deref()
            .and_then(|index| index.0.get(&reply.key).copied())
            .and_then(|flag_entity| flags.get(flag_entity).ok())
        {
            Some((definition, state)) => {
                let locked_by_env = env
                    .as_deref()
                    .is_some_and(|env| env.0.contains_key(&definition.key.0));
                let row = FlagRowSnapshot::from((definition, state, locked_by_env));
                serde_json::to_string(&row).map_err(|error| error.to_string())
            }
            None => Err(serde_json::json!({
                "code": "unknown_flag",
                "key": reply.key,
                "message": format!("unknown feature flag `{}`", reply.key),
            })
            .to_string()),
        };
        replies.push((reply.request_id, result));
        commands.entity(entity).despawn();
    }
    replies
}

fn send_query_results(
    In(replies): In<Vec<(AgentRequestId, Result<String, String>)>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for (request_id, result) in replies {
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(request_id, result),
        )));
    }
}
