use std::collections::HashMap;

use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
use vmux_ecs::browser::{
    BrowserInteractResponse, BrowserNavigationSnapshotResponse, BrowserScrollResponse,
    BrowserSnapshotRequest, BrowserSnapshotResponse,
};
use vmux_ecs::time::{DeadlinePlugin, TimePlugin};
use vmux_layout::Browser;
use vmux_layout::active_pane::ActivePaneQuery;

use crate::dom_snapshot::{RawSnapshot, Snapshot};
use crate::page_backend::{
    PageAutomationSet, PageDocRevision, PageSnapshotCompleted, PageSnapshotDispatch,
};
use pending_nav::{NavSnapshotDeadline, drive_pending_nav_snapshots};
use routes::{
    NavigationSnapshotResponseRoute, SnapshotResponseRoute, SnapshotResponseRouteOps,
    SnapshotRouteQueries, SnapshotRouteTarget,
};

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
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<NavSnapshotDeadline>::default())
            .add_message::<BrowserSnapshotRequest>()
            .add_message::<BrowserSnapshotResponse>()
            .add_message::<BrowserScrollResponse>()
            .add_message::<BrowserInteractResponse>()
            .add_message::<BrowserNavigationSnapshotResponse>()
            .add_systems(
                Update,
                drive_pending_nav_snapshots
                    .in_set(crate::BrowserSystemSet::DrivePendingNavigationSnapshots)
                    .after(crate::BrowserSystemSet::ApplyPendingNavigation)
                    .after(vmux_command::WriteCommandRequests),
            )
            .add_systems(Update, start_snapshots.in_set(PageAutomationSet::Prepare))
            .add_systems(
                Update,
                (shape_results, cancel_missing_routes)
                    .chain()
                    .in_set(PageAutomationSet::Complete),
            );
    }
}

#[allow(clippy::too_many_arguments)]
fn start_snapshots(
    mut reader: MessageReader<BrowserSnapshotRequest>,
    targets: BrowserTarget,
    revisions: Query<&PageDocRevision>,
    navigation_routes: Query<(Entity, &NavigationSnapshotResponseRoute)>,
    scroll_routes: Query<(Entity, &crate::scroll::ScrollSnapshotResponseRoute)>,
    interact_routes: Query<(Entity, &crate::scroll::InteractSnapshotResponseRoute)>,
    mut dispatch: MessageWriter<PageSnapshotDispatch>,
    mut writer: MessageWriter<BrowserSnapshotResponse>,
    mut navigation_writer: MessageWriter<BrowserNavigationSnapshotResponse>,
    mut scroll_writer: MessageWriter<BrowserScrollResponse>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let explicit_target = request.webview.is_some() || request.pane.is_some();
        let webview = targets.resolve(request.webview, request.pane.as_deref());
        let nav = navigation_routes
            .iter()
            .find(|(_, r)| r.request_id == request.request_id)
            .map(|(e, _)| e);
        let scroll = scroll_routes
            .iter()
            .find(|(_, r)| r.request_id == request.request_id)
            .map(|(e, _)| e);
        let interact = interact_routes
            .iter()
            .find(|(_, r)| r.request_id == request.request_id)
            .map(|(e, _)| e);
        if let Some(target) = webview {
            let doc_revision = revisions.get(target).copied().unwrap_or_default();
            let route_target = SnapshotRouteTarget {
                webview: target,
                doc_revision,
                explicit_target,
            };
            if let Some(entity) = nav.or(scroll).or(interact) {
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
                request_id: SnapshotResponseRouteOps::encode_id(request.request_id),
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
        if let Some(entity) = nav {
            navigation_writer.write(BrowserNavigationSnapshotResponse {
                request_id: request.request_id,
                result,
            });
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(entity) = scroll {
            scroll_writer.write(BrowserScrollResponse {
                request_id: request.request_id,
                result,
            });
            commands.entity(entity).despawn();
            continue;
        }
        if let Some(entity) = interact {
            interact_writer.write(BrowserInteractResponse {
                request_id: request.request_id,
                result,
            });
            commands.entity(entity).despawn();
            continue;
        }
        writer.write(BrowserSnapshotResponse {
            request_id: request.request_id,
            result,
        });
    }
}

#[derive(SystemParam)]
pub(crate) struct BrowserTarget<'w, 's> {
    active: ActivePaneQuery<'w, 's>,
    targets: vmux_layout::target::BrowserTargets<'w, 's>,
}

impl BrowserTarget<'_, '_> {
    pub(crate) fn resolve(&self, webview: Option<Entity>, pane: Option<&str>) -> Option<Entity> {
        if let Some(webview) = webview {
            return self.targets.is_settled_webview(webview).then_some(webview);
        }
        if pane.is_some() {
            return self.resolve_pane(pane);
        }
        self.resolve_pane(None).or_else(|| {
            self.targets
                .most_recent_webview()
                .filter(|webview| self.targets.is_settled_webview(*webview))
        })
    }

    pub(crate) fn resolve_pane(&self, pane: Option<&str>) -> Option<Entity> {
        let target = match pane {
            Some(target) => self.targets.target(target),
            None => self
                .active
                .local()
                .pane
                .filter(|pane| self.targets.contains_pane(*pane))
                .map(vmux_layout::target::BrowserTarget::pane),
        }?;
        self.targets
            .webview(target)
            .filter(|webview| self.targets.is_settled_webview(*webview))
    }
}

#[allow(clippy::too_many_arguments)]
fn shape_results(
    mut reader: MessageReader<PageSnapshotCompleted>,
    routes: SnapshotRouteQueries,
    mut writer: MessageWriter<BrowserSnapshotResponse>,
    mut navigation_writer: MessageWriter<BrowserNavigationSnapshotResponse>,
    mut scroll_writer: MessageWriter<BrowserScrollResponse>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for completed in reader.read() {
        let Some(request_id) = SnapshotResponseRouteOps::decode_id(&completed.request_id) else {
            continue;
        };
        let Some((kind, entity, explicit_target)) =
            routes.find(request_id, completed.webview, completed.doc_revision)
        else {
            continue;
        };
        let current_revision = routes
            .revisions
            .get(completed.webview)
            .copied()
            .unwrap_or_default();
        let mapped = match &completed.result {
            Err(error) if error == "no page backend available" => {
                if kind == 0
                    && let Some(fallback) = routes.native_vmux_fallback(completed.webview)
                {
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
        match kind {
            0 => {
                navigation_writer.write(BrowserNavigationSnapshotResponse {
                    request_id,
                    result: mapped,
                });
            }
            1 => {
                scroll_writer.write(BrowserScrollResponse {
                    request_id,
                    result: mapped,
                });
            }
            2 => {
                interact_writer.write(BrowserInteractResponse {
                    request_id,
                    result: mapped,
                });
            }
            _ => {
                writer.write(BrowserSnapshotResponse {
                    request_id,
                    result: mapped,
                });
            }
        }
        commands.entity(entity).despawn();
    }
}

#[allow(clippy::too_many_arguments)]
fn cancel_missing_routes(
    browsers: Query<(), With<Browser>>,
    routes: Query<(Entity, &SnapshotResponseRoute, &SnapshotRouteTarget)>,
    navigation_routes: Query<(
        Entity,
        &NavigationSnapshotResponseRoute,
        &SnapshotRouteTarget,
    )>,
    scroll_routes: Query<(
        Entity,
        &crate::scroll::ScrollSnapshotResponseRoute,
        &SnapshotRouteTarget,
    )>,
    interact_routes: Query<(
        Entity,
        &crate::scroll::InteractSnapshotResponseRoute,
        &SnapshotRouteTarget,
    )>,
    mut writer: MessageWriter<BrowserSnapshotResponse>,
    mut navigation_writer: MessageWriter<BrowserNavigationSnapshotResponse>,
    mut scroll_writer: MessageWriter<BrowserScrollResponse>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    let message = || Err("browser page closed before snapshot completed".to_string());
    for (entity, route, target) in &routes {
        if !browsers.contains(target.webview) {
            writer.write(BrowserSnapshotResponse {
                request_id: route.request_id,
                result: message(),
            });
            commands.entity(entity).despawn();
        }
    }
    for (entity, route, target) in &navigation_routes {
        if !browsers.contains(target.webview) {
            navigation_writer.write(BrowserNavigationSnapshotResponse {
                request_id: route.request_id,
                result: message(),
            });
            commands.entity(entity).despawn();
        }
    }
    for (entity, route, target) in &scroll_routes {
        if !browsers.contains(target.webview) {
            scroll_writer.write(BrowserScrollResponse {
                request_id: route.request_id,
                result: message(),
            });
            commands.entity(entity).despawn();
        }
    }
    for (entity, route, target) in &interact_routes {
        if !browsers.contains(target.webview) {
            interact_writer.write(BrowserInteractResponse {
                request_id: route.request_id,
                result: message(),
            });
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::host::PendingNavigationSnapshot;
    use bevy::ecs::message::Messages;

    #[test]
    fn superseded_page_open_never_snapshots_the_replacement_page() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_message::<BrowserSnapshotRequest>()
            .add_message::<vmux_ecs::service::ServiceRequest>()
            .add_systems(Update, drive_pending_nav_snapshots);
        let stale = vmux_ecs::PageOpenId::new();
        let current = vmux_ecs::PageOpenId::new();
        let stack = app
            .world_mut()
            .spawn(vmux_ecs::PageNavigation::new(current))
            .id();
        let webview = app.world_mut().spawn(Browser).id();
        let pending = app
            .world_mut()
            .spawn(PendingNavigationSnapshot {
                webview,
                request_id: [7; 16],
                started: std::time::Duration::ZERO,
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
                .resource_mut::<Messages<vmux_ecs::service::ServiceRequest>>()
                .drain()
                .count(),
            1
        );
    }

    #[test]
    fn snapshot_results_follow_the_request_entity_route() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_message::<PageSnapshotCompleted>()
            .add_message::<BrowserSnapshotResponse>()
            .add_message::<BrowserScrollResponse>()
            .add_message::<BrowserInteractResponse>()
            .add_message::<BrowserNavigationSnapshotResponse>()
            .add_systems(Update, shape_results);

        let navigation_id = [1; 16];
        let query_id = [2; 16];
        let scroll_id = [3; 16];
        let navigation_route = app
            .world_mut()
            .spawn(NavigationSnapshotResponseRoute {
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
                    request_id: SnapshotResponseRouteOps::encode_id(request_id),
                    doc_revision: PageDocRevision::default(),
                    result: Ok("invalid".to_string()),
                });
        }

        app.update();

        let navigation = app
            .world_mut()
            .resource_mut::<Messages<BrowserNavigationSnapshotResponse>>()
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
        app.add_plugins(MinimalPlugins)
            .add_message::<PageSnapshotCompleted>()
            .add_message::<BrowserSnapshotResponse>()
            .add_message::<BrowserScrollResponse>()
            .add_message::<BrowserInteractResponse>()
            .add_message::<BrowserNavigationSnapshotResponse>()
            .add_systems(Update, shape_results);
        let request_id = [9; 16];
        app.world_mut()
            .resource_mut::<Messages<PageSnapshotCompleted>>()
            .write(PageSnapshotCompleted {
                webview: Entity::PLACEHOLDER,
                request_id: SnapshotResponseRouteOps::encode_id(request_id),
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
        app.add_plugins(MinimalPlugins)
            .add_message::<PageSnapshotCompleted>()
            .add_message::<BrowserSnapshotResponse>()
            .add_message::<BrowserScrollResponse>()
            .add_message::<BrowserInteractResponse>()
            .add_message::<BrowserNavigationSnapshotResponse>()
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
                request_id: SnapshotResponseRouteOps::encode_id(request_id),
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
                request_id: SnapshotResponseRouteOps::encode_id(stale_id),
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
