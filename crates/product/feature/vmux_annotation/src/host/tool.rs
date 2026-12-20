use std::time::SystemTime;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{
    Commands, Component, Entity, IntoScheduleConfigs, Message, MessageReader, MessageWriter, Query,
    Single,
};
use serde::Deserialize;
use vmux_api::BinEvent;
use vmux_api::annotation::{AnnotationAnchor, AnnotationItem, AnnotationStatus, VisualRegion};
use vmux_api::protocol::{AgentQueryResult, AgentRequest, AgentRequestId, ClientMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_feature::manifest::FeaturePlugin;
use vmux_tool::{
    AddedTool, ToolDispatchSet, ToolQuery, ToolQueryHandled, ToolQueryRequest, ToolQueryRouteSet,
};

use super::store::{AnnotationRecord, AnnotationRecords, AnnotationState, WallTimestamp};

pub struct AnnotationToolPlugin;

impl Plugin for AnnotationToolPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<FeaturePlugin<crate::Feature>>() {
            app.add_plugins(FeaturePlugin::<crate::Feature>::default());
        }
        app.add_message::<ToolQueryRequest>()
            .add_message::<ToolQueryHandled>()
            .add_message::<ServiceRequest>()
            .add_message::<super::capture::AnnotationCaptureRequest>()
            .add_message::<super::enrich::AnnotationDomEnrichRequest>()
            .add_message::<AnnotationListQuery>()
            .add_message::<AnnotationAddQuery>()
            .add_message::<AnnotationResolveQuery>()
            .add_systems(
                Update,
                (dispatch_list, dispatch_add, dispatch_resolve).in_set(ToolDispatchSet),
            )
            .add_systems(Update, route_queries.in_set(ToolQueryRouteSet))
            .add_systems(
                Update,
                (answer_list, answer_add, answer_resolve)
                    .after(ToolQueryRouteSet)
                    .in_set(super::AnnotationSet::Sync),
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

#[derive(Message)]
struct AnnotationListQuery {
    request_id: AgentRequestId,
}

#[derive(Message)]
struct AnnotationAddQuery {
    request_id: AgentRequestId,
    payload: AgentAnnotationAdd,
}

#[derive(Message)]
struct AnnotationResolveQuery {
    request_id: AgentRequestId,
    id: String,
}

fn dispatch_list(mut commands: Commands, calls: Query<Entity, AddedTool<AnnotationListTool>>) {
    for entity in &calls {
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&AgentAnnotationList)));
    }
}

fn dispatch_add(
    mut commands: Commands,
    calls: Query<(Entity, &AnnotationAddTool), AddedTool<AnnotationAddTool>>,
) {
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
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&payload)));
    }
}

fn dispatch_resolve(
    mut commands: Commands,
    calls: Query<(Entity, &AnnotationResolveTool), AddedTool<AnnotationResolveTool>>,
) {
    for (entity, args) in &calls {
        let payload = AgentAnnotationResolve {
            id: args.id.clone(),
        };
        commands
            .entity(entity)
            .insert(ToolQuery(AgentRequest::encode(&payload)));
    }
}

fn route_queries(
    mut queries: MessageReader<ToolQueryRequest>,
    mut handled: MessageWriter<ToolQueryHandled>,
    mut list_writer: MessageWriter<AnnotationListQuery>,
    mut add_writer: MessageWriter<AnnotationAddQuery>,
    mut resolve_writer: MessageWriter<AnnotationResolveQuery>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for request in queries.read() {
        if request.query.id == AgentAnnotationList::id() {
            handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentAnnotationList>() {
                Ok(Some(_)) => {
                    list_writer.write(AnnotationListQuery {
                        request_id: request.request_id,
                    });
                }
                Err(message) => {
                    service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                        AgentQueryResult::text(request.request_id, Err(message)),
                    )));
                }
                Ok(None) => {}
            }
        } else if request.query.id == AgentAnnotationAdd::id() {
            handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentAnnotationAdd>() {
                Ok(Some(payload)) => {
                    add_writer.write(AnnotationAddQuery {
                        request_id: request.request_id,
                        payload,
                    });
                }
                Err(message) => {
                    service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                        AgentQueryResult::text(request.request_id, Err(message)),
                    )));
                }
                Ok(None) => {}
            }
        } else if request.query.id == AgentAnnotationResolve::id() {
            handled.write(ToolQueryHandled(request.request_id));
            match request.query.decode::<AgentAnnotationResolve>() {
                Ok(Some(payload)) => {
                    resolve_writer.write(AnnotationResolveQuery {
                        request_id: request.request_id,
                        id: payload.id,
                    });
                }
                Err(message) => {
                    service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
                        AgentQueryResult::text(request.request_id, Err(message)),
                    )));
                }
                Ok(None) => {}
            }
        }
    }
}

fn answer_list(
    mut queries: MessageReader<AnnotationListQuery>,
    records: Query<&AnnotationRecord>,
    state: Option<Single<&AnnotationState>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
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
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(query.request_id, result),
        )));
    }
}

fn answer_add(
    mut queries: MessageReader<AnnotationAddQuery>,
    mut state: Option<Single<&mut AnnotationState>>,
    mut commands: Commands,
    mut capture_writer: MessageWriter<super::capture::AnnotationCaptureRequest>,
    mut enrich_writer: MessageWriter<super::enrich::AnnotationDomEnrichRequest>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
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
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(query.request_id, result),
        )));
    }
}

fn answer_resolve(
    mut queries: MessageReader<AnnotationResolveQuery>,
    mut records: Query<&mut AnnotationRecord>,
    mut state: Option<Single<&mut AnnotationState>>,
    mut service_requests: MessageWriter<ServiceRequest>,
) {
    for query in queries.read() {
        let result = match state.as_mut() {
            Some(state) => {
                let mut found = None;
                for mut record in &mut records {
                    if record.item.id == query.id {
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
                    None => Err(format!("annotation '{}' not found", query.id)),
                }
            }
            None => Err("annotation state is unavailable".to_string()),
        };
        service_requests.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(query.request_id, result),
        )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ActiveAnnotationSpace;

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
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), crate::AnnotationPlugin));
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
            query: AgentRequest::encode(&AgentAnnotationAdd {
                url: "https://vmux.ai/".into(),
                title: "Vmux".into(),
                page_kind: "browser".into(),
                body: "Tighten hero spacing".into(),
                x_bp: 5000,
                y_bp: 3000,
                width_bp: 0,
                height_bp: 0,
            })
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
            query: AgentRequest::encode(&AgentAnnotationResolve {
                id: added.id.clone(),
            })
            .unwrap(),
        });
        app.update();
        let resolved: AnnotationItem =
            serde_json::from_str(&drain_result(&mut app, resolve_id).unwrap()).unwrap();
        assert_eq!(resolved.status, AnnotationStatus::Resolved);

        let list_id = AgentRequestId([3; 16]);
        app.world_mut().write_message(ToolQueryRequest {
            request_id: list_id,
            query: AgentRequest::encode(&AgentAnnotationList).unwrap(),
        });
        app.update();
        let list_val: serde_json::Value =
            serde_json::from_str(&drain_result(&mut app, list_id).unwrap()).unwrap();
        assert_eq!(list_val["items"].as_array().unwrap().len(), 1);
        assert_eq!(list_val["items"][0]["status"], "Resolved");
    }
}
