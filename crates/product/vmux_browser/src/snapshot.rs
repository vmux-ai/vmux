use crate::dom_snapshot::{RawSnapshot, Snapshot};
use crate::host::PendingNavigationSnapshot;
use bevy::ecs::system::{Commands, SystemParam};
use bevy::prelude::*;
use bevy_cef::prelude::SnapshotResult;
use std::collections::HashMap;
use std::fmt::Write;
use vmux_ecs::browser::{
    BrowserInteractResponse, BrowserNavigationSnapshotResponse, BrowserScrollResponse,
    BrowserSnapshotRequest, BrowserSnapshotResponse,
};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};
use vmux_layout::active_pane::ActivePaneQuery;
use vmux_layout::{Browser, Loading};

struct NavSnapshotDeadline;

pub(crate) struct SnapshotPlugin;

#[derive(Component, Default, Clone, Debug)]
pub(crate) struct LastSnapshotRefs {
    pub refs: HashMap<u32, [i32; 4]>,
    pub viewport: Option<(i32, i32)>,
}

#[derive(Component)]
struct NavigationSnapshotResponseRoute {
    request_id: [u8; 16],
}

#[derive(Component)]
struct SnapshotResponseRoute {
    request_id: [u8; 16],
}

#[derive(Component)]
struct SnapshotRouteTarget(Entity);

struct SnapshotResponseRouteOps<'a>(#[allow(dead_code)] &'a SnapshotResponseRoute);

impl SnapshotResponseRouteOps<'_> {
    fn encode_id(id: [u8; 16]) -> String {
        let mut out = String::with_capacity(32);
        for byte in id {
            let _ = write!(&mut out, "{byte:02x}");
        }
        out
    }

    fn decode_id(value: &str) -> Option<[u8; 16]> {
        if value.len() != 32 || !value.is_ascii() {
            return None;
        }
        let mut bytes = [0u8; 16];
        for (index, slot) in bytes.iter_mut().enumerate() {
            *slot = u8::from_str_radix(value.get(index * 2..index * 2 + 2)?, 16).ok()?;
        }
        Some(bytes)
    }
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
            .add_systems(
                Update,
                (start_snapshots, shape_results, cancel_missing_routes)
                    .chain()
                    .in_set(crate::BrowserSystemSet::Snapshot)
                    .after(crate::BrowserSystemSet::Scroll)
                    .after(vmux_command::WriteCommandRequests),
            );
    }
}

#[allow(clippy::too_many_arguments)]
fn start_snapshots(
    mut reader: MessageReader<BrowserSnapshotRequest>,
    surfaces: crate::surface_bridge::BrowserSurface,
    targets: BrowserTarget,
    navigation_routes: Query<(Entity, &NavigationSnapshotResponseRoute)>,
    scroll_routes: Query<(Entity, &crate::scroll::ScrollSnapshotResponseRoute)>,
    interact_routes: Query<(Entity, &crate::scroll::InteractSnapshotResponseRoute)>,
    mut writer: MessageWriter<BrowserSnapshotResponse>,
    mut navigation_writer: MessageWriter<BrowserNavigationSnapshotResponse>,
    mut scroll_writer: MessageWriter<BrowserScrollResponse>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for request in reader.read() {
        let explicit_target = request.webview.is_some() || request.pane.is_some();
        let webview = targets.resolve(request.webview, request.pane.as_deref());
        let sent = webview
            .map(|webview| {
                surfaces.request_snapshot(
                    webview,
                    &SnapshotResponseRouteOps::encode_id(request.request_id),
                )
            })
            .unwrap_or(false);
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
        if sent {
            let target = webview.expect("sent snapshot requires target webview");
            if let Some(entity) = nav.or(scroll).or(interact) {
                commands
                    .entity(entity)
                    .try_insert(SnapshotRouteTarget(target));
            } else {
                commands.spawn((
                    SnapshotResponseRoute {
                        request_id: request.request_id,
                    },
                    SnapshotRouteTarget(target),
                ));
            }
            continue;
        }
        let message = if explicit_target {
            "browser target not found"
        } else {
            "no browser page to snapshot"
        };
        let result = Err(message.to_string());
        if let Some(entity) = nav {
            let native_vmux = webview.and_then(|wv| surfaces.native_vmux_metadata(wv));
            let nav_result = match native_vmux {
                Some(meta) => Ok(serde_json::json!({
                    "url": meta.url,
                    "title": meta.title,
                })
                .to_string()),
                None => result,
            };
            navigation_writer.write(BrowserNavigationSnapshotResponse {
                request_id: request.request_id,
                result: nav_result,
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
fn drive_pending_nav_snapshots(
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    clock: Option<Res<Clock>>,
    mut pending: Query<(
        Entity,
        &mut PendingNavigationSnapshot,
        Option<&Deadline<NavSnapshotDeadline>>,
    )>,
    navigations: Query<&vmux_ecs::PageNavigation>,
    loading_q: Query<(), With<Loading>>,
    alive_q: Query<(), With<Browser>>,
    ready_q: Query<(), With<vmux_ecs::page::PageReady>>,
    transitioning: Query<
        (),
        Or<(
            With<vmux_ecs::PageTransition>,
            With<vmux_layout::hosted_page::SurfaceHandoff>,
        )>,
    >,
    mut snapshot_writer: MessageWriter<BrowserSnapshotRequest>,
    mut service_requests: MessageWriter<vmux_ecs::service::ServiceRequest>,
    mut commands: Commands,
) {
    if pending.is_empty() {
        return;
    }
    let now = real_time
        .as_deref()
        .map(Time::elapsed)
        .or_else(|| virtual_time.as_deref().map(Time::elapsed))
        .unwrap_or_default();
    let instant_threshold = std::time::Duration::from_secs(2);
    let timeout_threshold = std::time::Duration::from_secs(10);
    for (entity, mut nav, deadline) in &mut pending {
        if let (Some(stack), Some(navigation)) = (nav.stack, nav.navigation)
            && !navigations
                .get(stack)
                .is_ok_and(|current| vmux_ecs::PageNavigationOps(*current).matches(navigation))
        {
            if let Some(response) = crate::host::PageOpenResponse::from_result(
                Some(nav.request_id),
                Err("navigation snapshot superseded by a newer page".to_string()),
            ) {
                service_requests.write(response);
            }
            commands.entity(entity).despawn();
            continue;
        }
        let elapsed_dur = now.saturating_sub(nav.started);
        let timed_out = elapsed_dur >= timeout_threshold;
        let alive = alive_q.contains(nav.webview);
        if alive && transitioning.contains(nav.webview) && !timed_out {
            if deadline.is_none()
                && let Some(clock) = clock.as_deref()
            {
                let remaining = timeout_threshold.saturating_sub(elapsed_dur);
                commands
                    .entity(entity)
                    .insert(Deadline::<NavSnapshotDeadline>::after(clock, remaining));
            }
            continue;
        }
        let ready = ready_q.contains(nav.webview);
        let loading = loading_q.contains(nav.webview);
        if loading {
            nav.saw_loading = true;
        }
        let settled = nav.saw_loading && !loading;
        let assume_instant = !nav.saw_loading && elapsed_dur >= instant_threshold;
        if !alive || ready && (settled || assume_instant) || timed_out {
            snapshot_writer.write(BrowserSnapshotRequest {
                request_id: nav.request_id,
                pane: nav.pane.clone(),
                webview: Some(nav.webview),
            });
            commands
                .entity(entity)
                .remove::<(PendingNavigationSnapshot, Deadline<NavSnapshotDeadline>)>()
                .insert(NavigationSnapshotResponseRoute {
                    request_id: nav.request_id,
                });
        } else if let Some(clock) = clock.as_deref() {
            let target = if !nav.saw_loading && elapsed_dur < instant_threshold {
                instant_threshold
            } else {
                timeout_threshold
            };
            let desired =
                vmux_ecs::time::ClockOps(clock).deadline(target.saturating_sub(elapsed_dur));
            if deadline.is_none_or(|current| current.at > desired) {
                commands
                    .entity(entity)
                    .insert(Deadline::<NavSnapshotDeadline>::at(desired));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn shape_results(
    mut reader: MessageReader<SnapshotResult>,
    routes: Query<(Entity, &SnapshotResponseRoute, Option<&SnapshotRouteTarget>)>,
    navigation_routes: Query<(
        Entity,
        &NavigationSnapshotResponseRoute,
        Option<&SnapshotRouteTarget>,
    )>,
    scroll_routes: Query<(
        Entity,
        &crate::scroll::ScrollSnapshotResponseRoute,
        Option<&SnapshotRouteTarget>,
    )>,
    interact_routes: Query<(
        Entity,
        &crate::scroll::InteractSnapshotResponseRoute,
        Option<&SnapshotRouteTarget>,
    )>,
    mut writer: MessageWriter<BrowserSnapshotResponse>,
    mut navigation_writer: MessageWriter<BrowserNavigationSnapshotResponse>,
    mut scroll_writer: MessageWriter<BrowserScrollResponse>,
    mut interact_writer: MessageWriter<BrowserInteractResponse>,
    mut commands: Commands,
) {
    for result in reader.read() {
        let Some(request_id) = SnapshotResponseRouteOps::decode_id(&result.request_id) else {
            continue;
        };
        let route_kind = if let Some((entity, _, _)) =
            navigation_routes.iter().find(|(_, route, target)| {
                route.request_id == request_id && target.is_none_or(|t| t.0 == result.webview)
            }) {
            Some((0u8, entity))
        } else if let Some((entity, _, _)) = scroll_routes.iter().find(|(_, route, target)| {
            route.request_id == request_id && target.is_none_or(|t| t.0 == result.webview)
        }) {
            Some((1u8, entity))
        } else if let Some((entity, _, _)) = interact_routes.iter().find(|(_, route, target)| {
            route.request_id == request_id && target.is_none_or(|t| t.0 == result.webview)
        }) {
            Some((2u8, entity))
        } else {
            routes
                .iter()
                .find(|(_, route, target)| {
                    route.request_id == request_id && target.is_none_or(|t| t.0 == result.webview)
                })
                .map(|(entity, _, _)| (3u8, entity))
        };
        let Some((kind, entity)) = route_kind else {
            continue;
        };
        let mapped = serde_json::from_str::<RawSnapshot>(&result.json)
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
                    .entity(result.webview)
                    .try_insert(LastSnapshotRefs { refs, viewport });
                serde_json::to_string(&snapshot).unwrap_or_default()
            })
            .map_err(|e| format!("snapshot parse error: {e}"));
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
        if !browsers.contains(target.0) {
            writer.write(BrowserSnapshotResponse {
                request_id: route.request_id,
                result: message(),
            });
            commands.entity(entity).despawn();
        }
    }
    for (entity, route, target) in &navigation_routes {
        if !browsers.contains(target.0) {
            navigation_writer.write(BrowserNavigationSnapshotResponse {
                request_id: route.request_id,
                result: message(),
            });
            commands.entity(entity).despawn();
        }
    }
    for (entity, route, target) in &scroll_routes {
        if !browsers.contains(target.0) {
            scroll_writer.write(BrowserScrollResponse {
                request_id: route.request_id,
                result: message(),
            });
            commands.entity(entity).despawn();
        }
    }
    for (entity, route, target) in &interact_routes {
        if !browsers.contains(target.0) {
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
            .add_message::<SnapshotResult>()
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
                .resource_mut::<Messages<SnapshotResult>>()
                .write(SnapshotResult {
                    webview: Entity::PLACEHOLDER,
                    request_id: SnapshotResponseRouteOps::encode_id(request_id),
                    json: "invalid".to_string(),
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
            .add_message::<SnapshotResult>()
            .add_message::<BrowserSnapshotResponse>()
            .add_message::<BrowserScrollResponse>()
            .add_message::<BrowserInteractResponse>()
            .add_message::<BrowserNavigationSnapshotResponse>()
            .add_systems(Update, shape_results);
        let request_id = [9; 16];
        app.world_mut()
            .resource_mut::<Messages<SnapshotResult>>()
            .write(SnapshotResult {
                webview: Entity::PLACEHOLDER,
                request_id: SnapshotResponseRouteOps::encode_id(request_id),
                json: "invalid".to_string(),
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
    fn valid_native_vmux_snapshot_shapes_nodes_and_records_last_refs() {
        let mut app = App::new();
        app.add_plugins(MinimalPlugins)
            .add_message::<SnapshotResult>()
            .add_message::<BrowserSnapshotResponse>()
            .add_message::<BrowserScrollResponse>()
            .add_message::<BrowserInteractResponse>()
            .add_message::<BrowserNavigationSnapshotResponse>()
            .add_systems(Update, shape_results);

        let webview = app.world_mut().spawn(Browser).id();
        let request_id = [4; 16];
        app.world_mut().spawn((
            SnapshotResponseRoute { request_id },
            SnapshotRouteTarget(webview),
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
            .resource_mut::<Messages<SnapshotResult>>()
            .write(SnapshotResult {
                webview,
                request_id: SnapshotResponseRouteOps::encode_id(request_id),
                json: raw_json,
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
    }
}
