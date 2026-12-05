use std::sync::Arc;

use bevy::prelude::*;
use vmux_api::protocol::{AgentQueryResult, AgentRequestId, ClientMessage};
use vmux_ecs::service::ServiceRequest;
use vmux_inspect::{
    RedactionRegistry, RuntimeIdentity, detail, diff as inspect_diff, graph as inspect_graph,
    snapshot as inspect_snapshot, world as inspect_world,
};

use super::{
    InspectDiffQuery, InspectEntityQuery, InspectGraphQuery, InspectRuntimesQuery,
    InspectSnapshotQuery, InspectWorldQuery,
};

fn write_replies(world: &mut World, replies: Vec<(AgentRequestId, Result<String, String>)>) {
    if replies.is_empty() {
        return;
    }
    let mut writer = world.resource_mut::<bevy::ecs::message::Messages<ServiceRequest>>();
    for (request_id, result) in replies {
        writer.write(ServiceRequest(ClientMessage::AgentQueryResult(
            AgentQueryResult::text(request_id, result),
        )));
    }
}

pub(super) fn runtimes(world: &mut World) {
    let requests: Vec<InspectRuntimesQuery> = world
        .resource_mut::<bevy::ecs::message::Messages<InspectRuntimesQuery>>()
        .drain()
        .collect();
    if requests.is_empty() {
        return;
    }
    let rows: Vec<_> = {
        let mut query = world.query::<&RuntimeIdentity>();
        query.iter(world).map(RuntimeIdentity::row).collect()
    };
    let encoded = serde_json::to_string(&rows).map_err(|error| error.to_string());
    let replies = requests
        .into_iter()
        .map(|req| (req.request_id, encoded.clone()))
        .collect();
    write_replies(world, replies);
}

pub(super) fn graph(world: &mut World) {
    let requests: Vec<InspectGraphQuery> = world
        .resource_mut::<bevy::ecs::message::Messages<InspectGraphQuery>>()
        .drain()
        .collect();
    if requests.is_empty() {
        return;
    }
    let graph = inspect_graph::read(world);
    let encoded = serde_json::to_string(&graph).map_err(|error| error.to_string());
    let replies = requests
        .into_iter()
        .map(|req| (req.request_id, encoded.clone()))
        .collect();
    write_replies(world, replies);
}

pub(super) fn world(world: &mut World) {
    let requests: Vec<InspectWorldQuery> = world
        .resource_mut::<bevy::ecs::message::Messages<InspectWorldQuery>>()
        .drain()
        .collect();
    if requests.is_empty() {
        return;
    }
    let redaction = world
        .get_resource::<RedactionRegistry>()
        .cloned()
        .unwrap_or_default();
    let replies = requests
        .into_iter()
        .map(|req| {
            let page = inspect_world::read_page(world, &req.query, &redaction);
            let encoded = serde_json::to_string(&page).map_err(|error| error.to_string());
            (req.request_id, encoded)
        })
        .collect();
    write_replies(world, replies);
}

pub(super) fn entity(world: &mut World) {
    let requests: Vec<InspectEntityQuery> = world
        .resource_mut::<bevy::ecs::message::Messages<InspectEntityQuery>>()
        .drain()
        .collect();
    if requests.is_empty() {
        return;
    }
    let redaction = world
        .get_resource::<RedactionRegistry>()
        .cloned()
        .unwrap_or_default();
    let replies = requests
        .into_iter()
        .map(|req| {
            let payload = if let Some(bits) = req.entity {
                Entity::try_from_bits(bits)
                    .ok_or_else(|| format!("invalid entity bits: {bits}"))
                    .and_then(|entity| {
                        detail::read_entity(world, entity, &redaction)
                            .ok_or_else(|| format!("entity not found: {bits}"))
                    })
                    .and_then(|detail| {
                        serde_json::to_string(&detail).map_err(|error| error.to_string())
                    })
            } else if let Some(name) = req.resource {
                detail::read_resource(world, &name, &redaction)
                    .ok_or_else(|| format!("resource not found: {name}"))
                    .and_then(|detail| {
                        serde_json::to_string(&detail).map_err(|error| error.to_string())
                    })
            } else {
                Err("inspect_entity requires either entity or resource".to_string())
            };
            (req.request_id, payload)
        })
        .collect();
    write_replies(world, replies);
}

pub(super) fn snapshot(world: &mut World) {
    let requests: Vec<InspectSnapshotQuery> = world
        .resource_mut::<bevy::ecs::message::Messages<InspectSnapshotQuery>>()
        .drain()
        .collect();
    if requests.is_empty() {
        return;
    }
    let replies = requests
        .into_iter()
        .map(|req| {
            let payload = if req.capture {
                inspect_snapshot::capture_into_world(world, req.label).and_then(|summary| {
                    serde_json::to_string(&summary).map_err(|error| error.to_string())
                })
            } else {
                let list = inspect_snapshot::list(world);
                serde_json::to_string(&list).map_err(|error| error.to_string())
            };
            (req.request_id, payload)
        })
        .collect();
    write_replies(world, replies);
}

pub(super) fn diff(world: &mut World) {
    let requests: Vec<InspectDiffQuery> = world
        .resource_mut::<bevy::ecs::message::Messages<InspectDiffQuery>>()
        .drain()
        .collect();
    if requests.is_empty() {
        return;
    }
    let redaction = world
        .get_resource::<RedactionRegistry>()
        .cloned()
        .unwrap_or_default();
    let replies = requests
        .into_iter()
        .map(|req| {
            let payload = inspect_snapshot::find_payload(world, &req.before)
                .ok_or_else(|| format!("snapshot not found: {}", req.before))
                .and_then(|before_data| {
                    let after_data = if let Some(after_id) = req.after {
                        inspect_snapshot::find_payload(world, &after_id)
                            .ok_or_else(|| format!("snapshot not found: {after_id}"))?
                    } else {
                        Arc::new(inspect_snapshot::capture_data(
                            world,
                            "live".to_string(),
                            &redaction,
                        ))
                    };
                    let diff = inspect_diff::compute(&before_data, &after_data);
                    serde_json::to_string(&diff).map_err(|error| error.to_string())
                });
            (req.request_id, payload)
        })
        .collect();
    write_replies(world, replies);
}
