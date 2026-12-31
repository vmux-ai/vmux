use std::time::SystemTime;

use bevy_app::prelude::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, In, IntoScheduleConfigs, IntoSystem, MessageWriter, Populated,
    PopulatedMessageReader, Query, Single,
};
use serde::Deserialize;
use vmux_api::annotation::{AnnotationAnchor, AnnotationItem, AnnotationStatus, VisualRegion};
use vmux_api::protocol::{
    AgentPayload, AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage,
};
use vmux_ecs::ToolCallSet;
use vmux_manifest::manifest::ManifestPlugin;
use vmux_tool::{AddedTool, QueryCall, QueryMessage, ToolInputPlugin, ToolQueryPlugin};
use vmux_transport::ServiceRequest;

use super::store::{AnnotationCreated, AnnotationRecord, AnnotationState, WallTimestamp};

pub struct AnnotationToolPlugin;

impl Plugin for AnnotationToolPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ManifestPlugin::new(crate::Feature::MANIFEST),
            super::capture_tool::CaptureToolPlugin,
            ToolInputPlugin::<AnnotationListTool>::default(),
            ToolInputPlugin::<AnnotationAddTool>::default(),
            ToolInputPlugin::<AnnotationResolveTool>::default(),
            ToolQueryPlugin::<AgentAnnotationList>::default(),
            ToolQueryPlugin::<AgentAnnotationAdd>::default(),
            ToolQueryPlugin::<AgentAnnotationResolve>::default(),
        ))
        .add_message::<super::capture::AnnotationCaptureRequest>()
        .add_message::<super::enrich::AnnotationDomEnrichRequest>()
        .add_systems(
            Update,
            (
                request_list.pipe(apply_queries),
                request_add.pipe(apply_queries),
                request_resolve.pipe(apply_queries),
            )
                .in_set(ToolCallSet::Dispatch),
        )
        .add_systems(
            PostUpdate,
            (
                answer_list.pipe(send_query_results),
                answer_add.pipe(send_query_results),
                answer_resolve.pipe(send_query_results),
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

fn request_list(
    calls: Populated<Entity, AddedTool<AnnotationListTool>>,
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

fn request_add(
    calls: Populated<(Entity, &AnnotationAddTool), AddedTool<AnnotationAddTool>>,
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

fn request_resolve(
    calls: Populated<(Entity, &AnnotationResolveTool), AddedTool<AnnotationResolveTool>>,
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

fn apply_queries(
    In(outcomes): In<Vec<(Entity, Result<AgentRequest, String>)>>,
    mut commands: Commands,
) {
    for (entity, query) in outcomes {
        commands.entity(entity).insert(QueryCall(query));
    }
}

fn answer_list(
    mut queries: PopulatedMessageReader<QueryMessage<AgentAnnotationList>>,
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
    mut queries: PopulatedMessageReader<QueryMessage<AgentAnnotationAdd>>,
    mut state: Option<Single<&mut AnnotationState>>,
    mut commands: Commands,
) -> Vec<(AgentRequestId, Result<String, String>)> {
    let mut replies = Vec::new();
    for query in queries.read() {
        let result = match state.as_mut() {
            Some(state) => {
                let payload = &query.payload;
                let trimmed = payload.body.trim().to_string();
                if trimmed.is_empty() {
                    Err("annotation body cannot be empty".to_string())
                } else {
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
                    let number = state.next_number.max(1);
                    state.next_number = number.saturating_add(1);
                    let now = u64::from(WallTimestamp(SystemTime::now()));
                    let item = AnnotationItem {
                        id: format!("ann-{}-{number}", state.active_space_id),
                        number,
                        space_id: state.active_space_id.clone(),
                        anchor,
                        body: trimmed,
                        status: AnnotationStatus::Open,
                        created_at_secs: now,
                        updated_at_secs: now,
                    };
                    commands.spawn(AnnotationRecord { item: item.clone() });
                    commands.trigger(AnnotationCreated(item.clone()));
                    state.dirty_store = true;
                    state.dirty_ui = true;
                    state.last_error = None;
                    serde_json::to_string(&item).map_err(|error| error.to_string())
                }
            }
            None => Err("annotation state is unavailable".to_string()),
        };
        replies.push((query.request_id, result));
    }
    replies
}

fn answer_resolve(
    mut queries: PopulatedMessageReader<QueryMessage<AgentAnnotationResolve>>,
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
                        record.item.updated_at_secs = u64::from(WallTimestamp(SystemTime::now()));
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
            AgentQueryResult::from((request_id, result)),
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::protocol::AgentRequestId;
    use vmux_test::Driver;
    use vmux_tool::QueryRequest;

    fn drain_result(app: &mut App, request_id: AgentRequestId) -> Result<String, String> {
        Driver(app)
            .drain_messages::<ServiceRequest>()
            .into_iter()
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
        let (mut app, _dir) = super::super::test_app("vmux-ann-tool", "mcp-space");
        app.update();

        let add_id = AgentRequestId([1; 16]);
        app.world_mut().write_message(QueryRequest {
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
        app.world_mut().write_message(QueryRequest {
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
        app.world_mut().write_message(QueryRequest {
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
