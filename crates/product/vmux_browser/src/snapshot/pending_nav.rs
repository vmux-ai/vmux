use bevy::prelude::*;
use vmux_ecs::browser::BrowserSnapshotRequest;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};
use vmux_ecs::{DomainSet, PipelinePlugin};
use vmux_layout::{Browser, Loading};

use crate::host::PendingNavigationSnapshot;

use super::routes::NavigationSnapshotResponseRoute;

struct NavSnapshotDeadline;

pub(super) struct PendingNavPlugin;

impl Plugin for PendingNavPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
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

#[allow(clippy::too_many_arguments)]
fn drive(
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
