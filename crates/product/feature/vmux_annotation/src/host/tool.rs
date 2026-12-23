use std::time::SystemTime;

use bevy_app::prelude::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, In, IntoScheduleConfigs, IntoSystem, MessageReader, MessageWriter,
    Query, Single,
};
use bevy_ecs::schedule::common_conditions::{any_with_component, on_message};
use serde::Deserialize;
use vmux_api::annotation::{AnnotationAnchor, AnnotationItem, AnnotationStatus, VisualRegion};
use vmux_api::protocol::{
    AgentPayload, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage,
};
use vmux_ecs::service::ServiceRequest;
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{AddedTool, ToolDispatchSet, ToolQuery, ToolQueryAppExt, ToolQueryMessage};

use super::store::{AnnotationRecord, AnnotationRecords, AnnotationState, WallTimestamp};

pub struct AnnotationToolPlugin;

impl Plugin for AnnotationToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::<crate::Feature>::default())
            .add_tool_query::<AgentAnnotationList>()
            .add_tool_query::<AgentAnnotationAdd>()
            .add_tool_query::<AgentAnnotationResolve>()
            .add_message::<super::capture::AnnotationCaptureRequest>()
            .add_message::<super::enrich::AnnotationDomEnrichRequest>()
            .add_systems(
                Update,
                (
                    dispatch_list
                        .pipe(apply_tool_queries)
                        .run_if(any_with_component::<AnnotationListTool>),
                    dispatch_add
                        .pipe(apply_tool_queries)
                        .run_if(any_with_component::<AnnotationAddTool>),
                    dispatch_resolve
                        .pipe(apply_tool_queries)
                        .run_if(any_with_component::<AnnotationResolveTool>),
                )
                    .in_set(ToolDispatchSet),
            )
            .add_systems(
                PostUpdate,
                (
                    answer_list
                        .pipe(send_query_results)
                        .run_if(on_message::<ToolQueryMessage<AgentAnnotationList>>),
                    answer_add
                        .pipe(send_query_results)
                        .run_if(on_message::<ToolQueryMessage<AgentAnnotationAdd>>),
                    answer_resolve
                        .pipe(send_query_results)
                        .run_if(on_message::<ToolQueryMessage<AgentAnnotationResolve>>),
                ),
            );
    }
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnnotationListTool {}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnnotationAddTool {
    url: String,
    title: Option<String>,
    page_kind: Option<String>,
    body: String,
    x_bp: Option<u16>,
    y_bp: Option<u16>,
    width_bp: Option<u16>,
    height_bp: Option<u16>,
}

#[vmux_tool::input]
#[derive(Component, Deserialize)]
#[serde(deny_unknown_fields)]
struct AnnotationResolveTool {
    id: String,
}

#[vmux_api::agent]
struct AgentAnnotationList;

#[vmux_api::agent]
struct AgentAnnotationAdd {
    url: String,
    title: String,
    page_kind: String,
    body: String,
    x_bp: u16,
    y_bp: u16,
    width_bp: u16,
    height_bp: u16,
}

#[vmux_api::agent]
struct AgentAnnotationResolve {
    id: String,
}

fn dispatch_list(
    calls: Query<Entity, AddedTool<AnnotationListTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for entity in &calls {
        outcomes.push((
            entity,
            AgentRequest::try_from(AgentPayload(&AgentAnnotationList)),
        ));
    }
    outcomes
}

fn dispatch_add(
    calls: Query<(Entity, &AnnotationAddTool), AddedTool<AnnotationAddTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &calls {
        let payload = AgentAnnotationAdd {
            url: args.url.clone(),
            title: args.title.clone().unwrap_or_default(),
            page_kind: args.page_kind.clone().unwrap_or_else(|| "page".to_string()),
            body: args.body.clone(),
            x_bp: args.x_bp.unwrap_or(0).min(10_000),
            y_bp: args.y_bp.unwrap_or(0).min(10_000),
            width_bp: args.width_bp.unwrap_or(0).min(10_000),
            height_bp: args.height_bp.unwrap_or(0).min(10_000),
        };
        outcomes.push((entity, AgentRequest::try_from(AgentPayload(&payload))));
    }
    outcomes
}

fn dispatch_resolve(
    calls: Query<(Entity, &AnnotationResolveTool), AddedTool<AnnotationResolveTool>>,
) -> Vec<(Entity, Result<AgentRequest, String>)> {
    let mut outcomes = Vec::new();
    for (entity, args) in &calls {
        let payload = AgentAnnotationResolve {
            id: args.id.clone(),
        };
        outcomes.push((entity, AgentRequest::try_from(AgentPayload(&payload))));
    }
    outcomes
}

fn apply_tool_queries(
    In(outcomes): In<Vec<(Entity, Result<AgentRequest, String>)>>,
    mut commands: Commands,
) {
    for (entity, query) in outcomes {
        commands.entity(entity).insert(ToolQuery(query));
    }
}

fn answer_list(
    mut queries: MessageReader<ToolQueryMessage<AgentAnnotationList>>,
    records: Query<&AnnotationRecord>,
    state: Option<Single<&AnnotationState>>,
) -> Vec<(AgentRequestId, Result<String, String>)> {
    let mut replies = Vec::new();
    for query in queries.read() {
        let result = match state.as_deref() {
            Some(state) => {
                let mut items: Vec<AnnotationItem> = records
                    .iter()
                    .filter(|rec| rec.item.space_id == state.active_space_id)
                    .map(|rec| rec.item.clone())
                    .collect();
                items.sort_by_key(|item| item.number);
                serde_json::to_string(&serde_json::json!({
                    "space_id": state.active_space_id,
                    "items": items,
                }))
                .map_err(|error| error.to_string())
            }
            None => Err("annotation state is unavailable".to_string()),
        };
        replies.push((query.request_id, result));
    }
    replies
}

fn answer_add(
    mut queries: MessageReader<ToolQueryMessage<AgentAnnotationAdd>>,
    mut state: Option<Single<&mut AnnotationState>>,
    mut commands: Commands,
    mut capture_writer: MessageWriter<super::capture::AnnotationCaptureRequest>,
    mut enrich_writer: MessageWriter<super::enrich::AnnotationDomEnrichRequest>,
) -> Vec<(AgentRequestId, Result<String, String>)> {
    let mut replies = Vec::new();
    for query in queries.read() {
        let result = match state.as_mut() {
            Some(state) => {
                let payload = &query.payload;
                let anchor = AnnotationAnchor::VisualRegion {
                    url: payload.url.clone(),
                    title: payload.title.clone(),
                    page_kind: payload.page_kind.clone(),
                    region: VisualRegion {
                        x_bp: payload.x_bp,
                        y_bp: payload.y_bp,
                        width_bp: payload.width_bp,
                        height_bp: payload.height_bp,
                        crop_path: None,
                        context_path: None,
                    },
                };
                match AnnotationRecords::create_in(
                    state,
                    &mut commands,
                    &mut capture_writer,
                    &mut enrich_writer,
                    anchor,
                    payload.body.clone(),
                ) {
                    Some(item) => serde_json::to_string(&item).map_err(|error| error.to_string()),
                    None => Err("annotation body cannot be empty".to_string()),
                }
            }
            None => Err("annotation state is unavailable".to_string()),
        };
        replies.push((query.request_id, result));
    }
    replies
}

fn answer_resolve(
    mut queries: MessageReader<ToolQueryMessage<AgentAnnotationResolve>>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: Option<Single<&mut AnnotationState>>,
) -> Vec<(AgentRequestId, Result<String, String>)> {
    let mut replies = Vec::new();
    for query in queries.read() {
        let result = match state.as_mut() {
            Some(state) => {
                let mut found = None;
                for mut record in &mut records {
                    if record.item.id == query.payload.id {
                        record.item.status = AnnotationStatus::Resolved;
                        record.item.updated_at_secs = WallTimestamp(SystemTime::now()).secs();
                        state.dirty_store = true;
                        state.dirty_ui = true;
                        found = Some(record.item.clone());
                        break;
                    }
                }
                match found {
                    Some(item) => serde_json::to_string(&item).map_err(|error| error.to_string()),
                    None => Err(format!("annotation '{}' not found", query.payload.id)),
                }
            }
            None => Err("annotation state is unavailable".to_string()),
        };
        replies.push((query.request_id, result));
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ActiveAnnotationSpace;
    use vmux_api::protocol::AgentRequestId;
    use vmux_tool::ToolQueryRequest;

    fn drain_result(app: &mut App, request_id: AgentRequestId) -> Result<String, String> {
        let mut reader = app
            .world_mut()
            .resource_mut::<bevy_ecs::prelude::Messages<ServiceRequest>>();
        reader
            .drain()
            .find_map(|ServiceRequest(msg)| match msg {
                ClientMessage::AgentQueryResult(res) if res.request_id == request_id => {
                    if res.is_error {
                        Some(Err(res.content))
                    } else {
                        Some(Ok(res.content))
                    }
                }
                _ => None,
            })
            .expect("query result")
    }

    #[test]
    fn mcp_add_list_and_resolve_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_ecs::UiIpcPlugin,
            vmux_feature::RegistryPlugin,
            crate::AnnotationPlugin,
        ));
        app.world_mut()
            .query::<&mut AnnotationState>()
            .single_mut(app.world_mut())
            .unwrap()
            .store_root = Some(dir.path().to_path_buf());
        app.world_mut()
            .insert_resource(ActiveAnnotationSpace("mcp-space".to_string()));
        app.update();

        let add_id = AgentRequestId([1; 16]);
        app.world_mut().write_message(ToolQueryRequest {
            request_id: add_id,
            query: AgentRequest::try_from(AgentPayload(&AgentAnnotationAdd {
                url: "https://vmux.ai/".into(),
                title: "Vmux".into(),
                page_kind: "browser".into(),
                body: "Tighten hero spacing".into(),
                x_bp: 5000,
                y_bp: 3000,
                width_bp: 0,
                height_bp: 0,
            }))
            .unwrap(),
        });
        app.update();
        let added: AnnotationItem =
            serde_json::from_str(&drain_result(&mut app, add_id).unwrap()).unwrap();
        assert_eq!(added.number, 1);
        assert_eq!(added.status, AnnotationStatus::Open);

        let resolve_id = AgentRequestId([2; 16]);
        app.world_mut().write_message(ToolQueryRequest {
            request_id: resolve_id,
            query: AgentRequest::try_from(AgentPayload(&AgentAnnotationResolve {
                id: added.id.clone(),
            }))
            .unwrap(),
        });
        app.update();
        let resolved: AnnotationItem =
            serde_json::from_str(&drain_result(&mut app, resolve_id).unwrap()).unwrap();
        assert_eq!(resolved.status, AnnotationStatus::Resolved);

        let list_id = AgentRequestId([3; 16]);
        app.world_mut().write_message(ToolQueryRequest {
            request_id: list_id,
            query: AgentRequest::try_from(AgentPayload(&AgentAnnotationList)).unwrap(),
        });
        app.update();
        let list_val: serde_json::Value =
            serde_json::from_str(&drain_result(&mut app, list_id).unwrap()).unwrap();
        assert_eq!(list_val["items"].as_array().unwrap().len(), 1);
        assert_eq!(list_val["items"][0]["status"], "Resolved");
    }
}
