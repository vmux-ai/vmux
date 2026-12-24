use bevy::prelude::*;
use vmux_ecs::browser::BrowserSnapshotRequest;
use vmux_ecs::time::{Deadline, DeadlinePlugin};
use vmux_ecs::{DomainSet, PipelinePlugin};
use vmux_layout::{Browser, Loading};

use crate::host::PendingNavigationSnapshot;

use super::routes::NavigationSnapshotResponseRoute;

struct NavSnapshotDeadline;

pub(super) struct PendingNavPlugin;

impl Plugin for PendingNavPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            DeadlinePlugin::<NavSnapshotDeadline>::default(),
        ))
        .add_systems(
            Update,
            drive
                .in_set(crate::BrowserSystemSet::DrivePendingNavigationSnapshots)
                .after(crate::BrowserSystemSet::ApplyPendingNavigation)
                .after(DomainSet::Command),
        );
    }
}

#[allow(clippy::type_complexity)]
fn drive(
    time: crate::page::PageClock,
    mut pending: Query<(
        Entity,
        &mut PendingNavigationSnapshot,
        Option<&Deadline<NavSnapshotDeadline>>,
    )>,
    navigations: Query<&vmux_ecs::PageNavigation>,
    webviews: Query<
        (
            Has<Loading>,
            Has<vmux_ecs::page::PageReady>,
            Has<vmux_ecs::PageTransition>,
            Has<vmux_layout::hosted_page::SurfaceHandoff>,
        ),
        With<Browser>,
    >,
    mut snapshot_writer: MessageWriter<BrowserSnapshotRequest>,
    mut service_requests: MessageWriter<vmux_ecs::service::ServiceRequest>,
    mut commands: Commands,
) {
    if pending.is_empty() {
        return;
    }
    let now = time.uptime();
    let instant_threshold = std::time::Duration::from_secs(2);
    let timeout_threshold = std::time::Duration::from_secs(10);
    for (entity, mut nav, deadline) in &mut pending {
        if let (Some(stack), Some(navigation)) = (nav.stack, nav.navigation)
            && !navigations
                .get(stack)
                .is_ok_and(|current| vmux_ecs::PageNavigationOps(*current).matches(navigation))
        {
            if let Some(response) = crate::host::PageOpenResponse(Some(nav.request_id))
                .service_request(Err(
                    "navigation snapshot superseded by a newer page".to_string()
                ))
            {
                service_requests.write(response);
            }
            commands.entity(entity).despawn();
            continue;
        }
        let elapsed_dur = now.saturating_sub(nav.started);
        let timed_out = elapsed_dur >= timeout_threshold;
        let webview_state = webviews.get(nav.webview).ok();
        let alive = webview_state.is_some();
        let (loading, ready, is_transitioning) = match webview_state {
            Some((loading, ready, page_transition, surface_handoff)) => {
                (loading, ready, page_transition || surface_handoff)
            }
            None => (false, false, false),
        };
        if alive && is_transitioning && !timed_out {
            if deadline.is_none()
                && let Some(clock) = time.clock()
            {
                let remaining = timeout_threshold.saturating_sub(elapsed_dur);
                commands
                    .entity(entity)
                    .insert(Deadline::<NavSnapshotDeadline>::after(clock, remaining));
            }
            continue;
        }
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
        } else if let Some(clock) = time.clock() {
            let target = if !nav.saw_loading && elapsed_dur < instant_threshold {
                instant_threshold
            } else {
                timeout_threshold
            };
            let desired = clock.deadline(target.saturating_sub(elapsed_dur));
            if deadline.is_none_or(|current| current.at > desired) {
                commands
                    .entity(entity)
                    .insert(Deadline::<NavSnapshotDeadline>::at(desired));
            }
        }
    }
}
