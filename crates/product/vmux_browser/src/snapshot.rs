use std::collections::HashMap;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Commands;
use vmux_api::VmuxRoute;
use vmux_contract::browser::{
    BrowserInteractResponse, BrowserScrollResponse, BrowserSnapshotRequest,
    BrowserSnapshotResponse, NavigationSnapshotReply,
};
use vmux_contract::layout::surface::Browser;
use vmux_ecs::PageMetadata;

use crate::page_backend::{
    PageAutomationSet, PageDocRevision, PageSnapshotCompleted, PageSnapshotDispatch,
};
use crate::scroll::PageInteractionTargets;
use pending_nav::PendingNavPlugin;
#[cfg(test)]
use routes::NavigationSnapshotRoute;
use routes::{
    AnySnapshotRoute, SnapshotResponseRoute, SnapshotRouteEntry, SnapshotRouteReply,
    SnapshotRouteTarget,
};
use vmux_page::webview::dom_snapshot::{RawSnapshot, Snapshot};

mod pending_nav;
mod routes;

pub(crate) struct SnapshotPlugin;

#[derive(Component, Default, Clone, Debug)]
pub(crate) struct LastSnapshotRefs {
    pub refs: HashMap<u32, [i32; 4]>,
    pub viewport: Option<(i32, i32)>,
    pub doc_revision: PageDocRevision,
}

impl Plugin for SnapshotPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(PendingNavPlugin)
            .add_message::<BrowserSnapshotRequest>()
            .add_message::<BrowserSnapshotResponse>()
            .add_message::<BrowserScrollResponse>()
            .add_message::<BrowserInteractResponse>()
            .add_message::<NavigationSnapshotReply>()
            .add_systems(
                PostUpdate,
                start_snapshots.in_set(PageAutomationSet::Prepare),
            )
            .add_systems(
                PostUpdate,
                (shape_results, cancel_missing_routes)
                    .chain()
                    .in_set(PageAutomationSet::Complete),
            );
    }
}

fn start_snapshots(
    mut reader: PopulatedMessageReader<BrowserSnapshotRequest>,
    targets: PageInteractionTargets,
    routes: Query<SnapshotRouteEntry, AnySnapshotRoute>,
    revisions: Query<&PageDocRevision>,
    mut dispatch: MessageWriter<PageSnapshotDispatch>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let explicit_target = request.webview.is_some() || request.pane.is_some();
        let webview = targets.resolve_target(request.webview, request.pane.as_deref());
        let existing = routes
            .iter()
            .filter_map(|entry| {
                if entry
                    .navigation
                    .is_some_and(|r| r.request_id == request.request_id)
                {
                    return Some((0u8, entry.entity));
                }
                if entry
                    .scroll
                    .is_some_and(|r| r.request_id == request.request_id)
                {
                    return Some((1u8, entry.entity));
                }
                if entry
                    .interact
                    .is_some_and(|r| r.request_id == request.request_id)
                {
                    return Some((2u8, entry.entity));
                }
                None
            })
            .min_by_key(|(kind, _)| *kind);
        if let Some(target) = webview {
            let doc_revision = revisions.get(target).copied().unwrap_or_default();
            let route_target = SnapshotRouteTarget {
                webview: target,
                doc_revision,
                explicit_target,
            };
            if let Some((_, entity)) = existing {
                commands.entity(entity).try_insert(route_target);
            } else {
                commands.spawn((
                    SnapshotResponseRoute {
                        request_id: request.request_id,
                    },
                    route_target,
                ));
            }
            dispatch.write(PageSnapshotDispatch {
                request_id: String::from(SnapshotResponseRoute {
                    request_id: request.request_id,
                }),
                webview: target,
                doc_revision,
            });
            continue;
        }
        let message = if explicit_target {
            "browser target not found"
        } else {
            "no browser page to snapshot"
        };
        let result = Err(message.to_string());
        if let Some((kind, entity)) = existing {
            commands.queue(SnapshotRouteReply {
                kind,
                request_id: request.request_id,
                result,
            });
            commands.entity(entity).despawn();
            continue;
        }
        commands.queue(SnapshotRouteReply {
            kind: 3,
            request_id: request.request_id,
            result,
        });
    }
}

fn shape_results(
    mut reader: PopulatedMessageReader<PageSnapshotCompleted>,
    routes: Query<SnapshotRouteEntry, AnySnapshotRoute>,
    revisions: Query<&PageDocRevision>,
    metadata: Query<(Option<&PageMetadata>, Option<&ChildOf>)>,
    mut commands: Commands,
) {
    for completed in reader.read() {
        let Ok(SnapshotResponseRoute { request_id }) =
            SnapshotResponseRoute::try_from(completed.request_id.as_str())
        else {
            continue;
        };
        let Some((kind, entity, explicit_target)) = routes
            .iter()
            .filter_map(|entry| {
                if !entry.target.is_none_or(|t| {
                    t.webview == completed.webview && t.doc_revision == completed.doc_revision
                }) {
                    return None;
                }
                let kind = if entry.navigation.is_some_and(|r| r.request_id == request_id) {
                    0u8
                } else if entry.scroll.is_some_and(|r| r.request_id == request_id) {
                    1u8
                } else if entry.interact.is_some_and(|r| r.request_id == request_id) {
                    2u8
                } else if entry.response.is_some_and(|r| r.request_id == request_id) {
                    3u8
                } else {
                    return None;
                };
                Some((
                    kind,
                    entry.entity,
                    entry.target.is_some_and(|t| t.explicit_target),
                ))
            })
            .min_by_key(|(kind, _, _)| *kind)
        else {
            continue;
        };
        let current_revision = revisions
            .get(completed.webview)
            .copied()
            .unwrap_or_default();
        let mapped = match &completed.result {
            Err(error) if error == "no page backend available" => {
                let fallback = (kind == 0).then(|| {
                    let (own, parent) = metadata.get(completed.webview).ok()?;
                    let meta = own
                        .or_else(|| metadata.get(parent?.parent()).ok()?.0)
                        .filter(|m| VmuxRoute::try_from(m.url.as_str()).is_ok())?;
                    Some(serde_json::json!({ "url": meta.url, "title": meta.title }).to_string())
                });
                if let Some(Some(fallback)) = fallback {
                    Ok(fallback)
                } else if explicit_target {
                    Err("browser target not found".to_string())
                } else {
                    Err("no browser page to snapshot".to_string())
                }
            }
            Err(error) => Err(error.clone()),
            Ok(_) if current_revision != completed.doc_revision => {
                Err("page navigated before snapshot completed".to_string())
            }
            Ok(json) => serde_json::from_str::<RawSnapshot>(json)
                .map(|raw| {
                    let snapshot = Snapshot::from(raw);
                    let refs: HashMap<u32, [i32; 4]> = snapshot
                        .nodes
                        .iter()
                        .map(|node| (node.reference, node.bbox))
                        .collect();
                    let viewport = snapshot
                        .viewport
                        .as_ref()
                        .map(|viewport| (viewport.width, viewport.height));
                    commands
                        .entity(completed.webview)
                        .try_insert(LastSnapshotRefs {
                            refs,
                            viewport,
                            doc_revision: completed.doc_revision,
                        });
                    serde_json::to_string(&snapshot).unwrap_or_default()
                })
                .map_err(|e| format!("snapshot parse error: {e}")),
        };
        commands.queue(SnapshotRouteReply {
            kind,
            request_id,
            result: mapped,
        });
        commands.entity(entity).despawn();
    }
}

fn cancel_missing_routes(
    browsers: Query<(), With<Browser>>,
    routes: Query<SnapshotRouteEntry, AnySnapshotRoute>,
    mut commands: Commands,
) {
    for entry in &routes {
        if !entry.target.is_some_and(|t| !browsers.contains(t.webview)) {
            continue;
        }
        let Some((kind, request_id)) = entry
            .navigation
            .map(|r| (0u8, r.request_id))
            .or_else(|| entry.scroll.map(|r| (1u8, r.request_id)))
            .or_else(|| entry.interact.map(|r| (2u8, r.request_id)))
            .or_else(|| entry.response.map(|r| (3u8, r.request_id)))
        else {
            continue;
        };
        commands.queue(SnapshotRouteReply {
            kind,
            request_id,
            result: Err("browser page closed before snapshot completed".to_string()),
        });
        commands.entity(entry.entity).despawn();
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::host::PendingNavigationSnapshot;
    use bevy_ecs::message::Messages;
    use vmux_ecs::time::TimePlugin as VmuxTimePlugin;

    #[test]
    fn superseded_page_open_never_snapshots_the_replacement_page() {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            VmuxTimePlugin,
            PendingNavPlugin,
        ))
        .add_message::<BrowserSnapshotRequest>()
        .add_message::<vmux_transport::ServiceRequest>();
        let stale = vmux_ecs::PageOpenId::new();
        let current = vmux_ecs::PageOpenId::new();
        let stack = app
            .world_mut()
            .spawn(vmux_contract::PageNavigation(current))
            .id();
        let webview = app.world_mut().spawn(Browser).id();
        let pending = app
            .world_mut()
            .spawn(PendingNavigationSnapshot {
                webview,
                request_id: [7; 16],
                started: Duration::ZERO,
                saw_loading: false,
                pane: None,
                stack: Some(stack),
                navigation: Some(stale),
            })
            .id();

        app.update();

        assert!(app.world().get_entity(pending).is_err());
        assert!(
            app.world_mut()
                .resource_mut::<Messages<BrowserSnapshotRequest>>()
                .drain()
                .next()
                .is_none()
        );
        assert_eq!(
            app.world_mut()
                .resource_mut::<Messages<vmux_transport::ServiceRequest>>()
                .drain()
                .count(),
            1
        );
    }

    #[test]
    fn snapshot_results_follow_the_request_entity_route() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_message::<PageSnapshotCompleted>()
            .add_message::<BrowserSnapshotResponse>()
            .add_message::<BrowserScrollResponse>()
            .add_message::<BrowserInteractResponse>()
            .add_message::<NavigationSnapshotReply>()
            .add_systems(Update, shape_results);

        let navigation_id = [1; 16];
        let query_id = [2; 16];
        let scroll_id = [3; 16];
        let navigation_route = app
            .world_mut()
            .spawn(NavigationSnapshotRoute {
                request_id: navigation_id,
            })
            .id();
        let query_route = app
            .world_mut()
            .spawn(SnapshotResponseRoute {
                request_id: query_id,
            })
            .id();
        let scroll_route = app
            .world_mut()
            .spawn(crate::scroll::ScrollSnapshotResponseRoute {
                request_id: scroll_id,
            })
            .id();
        for request_id in [navigation_id, query_id, scroll_id] {
            app.world_mut()
                .resource_mut::<Messages<PageSnapshotCompleted>>()
                .write(PageSnapshotCompleted {
                    webview: Entity::PLACEHOLDER,
                    request_id: String::from(SnapshotResponseRoute { request_id }),
                    doc_revision: PageDocRevision::default(),
                    result: Ok("invalid".to_string()),
                });
        }

        app.update();

        let navigation = app
            .world_mut()
            .resource_mut::<Messages<NavigationSnapshotReply>>()
            .drain()
            .collect::<Vec<_>>();
        let query = app
            .world_mut()
            .resource_mut::<Messages<BrowserSnapshotResponse>>()
            .drain()
            .collect::<Vec<_>>();
        let scroll = app
            .world_mut()
            .resource_mut::<Messages<BrowserScrollResponse>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(navigation.len(), 1);
        assert_eq!(navigation[0].request_id, navigation_id);
        assert_eq!(query.len(), 1);
        assert_eq!(query[0].request_id, query_id);
        assert_eq!(scroll.len(), 1);
        assert_eq!(scroll[0].request_id, scroll_id);
        assert!(app.world().get_entity(navigation_route).is_err());
        assert!(app.world().get_entity(query_route).is_err());
        assert!(app.world().get_entity(scroll_route).is_err());
    }

    #[test]
    fn orphaned_snapshot_results_are_discarded() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_message::<PageSnapshotCompleted>()
            .add_message::<BrowserSnapshotResponse>()
            .add_message::<BrowserScrollResponse>()
            .add_message::<BrowserInteractResponse>()
            .add_message::<NavigationSnapshotReply>()
            .add_systems(Update, shape_results);
        let request_id = [9; 16];
        app.world_mut()
            .resource_mut::<Messages<PageSnapshotCompleted>>()
            .write(PageSnapshotCompleted {
                webview: Entity::PLACEHOLDER,
                request_id: String::from(SnapshotResponseRoute { request_id }),
                doc_revision: PageDocRevision::default(),
                result: Ok("invalid".to_string()),
            });

        app.update();

        assert!(
            app.world_mut()
                .resource_mut::<Messages<BrowserSnapshotResponse>>()
                .drain()
                .next()
                .is_none()
        );
    }

    #[test]
    fn valid_snapshot_shapes_nodes_and_rejects_stale_doc_revisions() {
        let mut app = App::new();
        app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
            .add_message::<PageSnapshotCompleted>()
            .add_message::<BrowserSnapshotResponse>()
            .add_message::<BrowserScrollResponse>()
            .add_message::<BrowserInteractResponse>()
            .add_message::<NavigationSnapshotReply>()
            .add_systems(Update, shape_results);

        let rev = PageDocRevision {
            surface_generation: 1,
            navigation_revision: 3,
        };
        let webview = app.world_mut().spawn((Browser, rev)).id();
        let request_id = [4; 16];
        app.world_mut().spawn((
            SnapshotResponseRoute { request_id },
            SnapshotRouteTarget {
                webview,
                doc_revision: rev,
                explicit_target: false,
            },
        ));
        let raw_json = serde_json::json!({
            "url": "vmux://projects/",
            "title": "Projects",
            "nodes": [
                {
                    "tag": "button",
                    "text": "New Project",
                    "value": "",
                    "attrs": [["aria-label", "New Project"]],
                    "bounds": [40, 20, 120, 32]
                }
            ],
            "viewport": {
                "scrollX": 0,
                "scrollY": 0,
                "width": 1280,
                "height": 720,
                "pageWidth": 1280,
                "pageHeight": 720
            }
        })
        .to_string();
        app.world_mut()
            .resource_mut::<Messages<PageSnapshotCompleted>>()
            .write(PageSnapshotCompleted {
                webview,
                request_id: String::from(SnapshotResponseRoute { request_id }),
                doc_revision: rev,
                result: Ok(raw_json.clone()),
            });

        app.update();

        let responses = app
            .world_mut()
            .resource_mut::<Messages<BrowserSnapshotResponse>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(responses.len(), 1);
        let body = responses[0].result.as_ref().expect("shaped snapshot");
        let parsed: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(parsed["url"], "vmux://projects/");
        assert_eq!(parsed["nodes"][0]["role"], "button");
        assert_eq!(parsed["nodes"][0]["name"], "New Project");
        let refs = app
            .world()
            .get::<LastSnapshotRefs>(webview)
            .expect("last snapshot refs recorded");
        assert_eq!(refs.refs.get(&0), Some(&[40, 20, 120, 32]));
        assert_eq!(refs.viewport, Some((1280, 720)));
        assert_eq!(refs.doc_revision, rev);

        let stale_id = [5; 16];
        let old_rev = PageDocRevision {
            surface_generation: 1,
            navigation_revision: 2,
        };
        app.world_mut().spawn((
            SnapshotResponseRoute {
                request_id: stale_id,
            },
            SnapshotRouteTarget {
                webview,
                doc_revision: old_rev,
                explicit_target: false,
            },
        ));
        app.world_mut()
            .resource_mut::<Messages<PageSnapshotCompleted>>()
            .write(PageSnapshotCompleted {
                webview,
                request_id: String::from(SnapshotResponseRoute {
                    request_id: stale_id,
                }),
                doc_revision: old_rev,
                result: Ok(raw_json),
            });
        app.update();

        let stale_responses = app
            .world_mut()
            .resource_mut::<Messages<BrowserSnapshotResponse>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(stale_responses.len(), 1);
        assert!(stale_responses[0].result.is_err());
    }
}
