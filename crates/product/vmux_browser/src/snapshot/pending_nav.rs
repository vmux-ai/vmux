use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_time::prelude::*;
use vmux_contract::PageNavigation;
use vmux_contract::browser::BrowserSnapshotRequest;
use vmux_contract::layout::surface::{Browser, Loading, SurfaceHandoff};
use vmux_ecs::page::PageReady;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{DomainSet, PageTransition, PipelinePlugin};

use crate::host::{PageOpenResponse, PendingNavigationSnapshot};

use super::routes::NavigationSnapshotRoute;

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

fn drive(
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    clock: Option<Res<Clock>>,
    mut pending: Populated<(
        Entity,
        &mut PendingNavigationSnapshot,
        Option<&Deadline<NavSnapshotDeadline>>,
    )>,
    navigations: Query<&PageNavigation>,
    webviews: Query<
        (
            Has<Loading>,
            Has<PageReady>,
            Has<PageTransition>,
            Has<SurfaceHandoff>,
        ),
        With<Browser>,
    >,
    mut commands: Commands,
) {
    let now = real_time
        .as_deref()
        .map(Time::elapsed)
        .or_else(|| virtual_time.as_deref().map(Time::elapsed))
        .unwrap_or_default();
    let instant_threshold = Duration::from_secs(2);
    let timeout_threshold = Duration::from_secs(10);
    for (entity, mut nav, deadline) in &mut pending {
        if let (Some(stack), Some(navigation)) = (nav.stack, nav.navigation)
            && !navigations
                .get(stack)
                .is_ok_and(|current| current.0 == navigation)
        {
            if let Ok(response) = vmux_transport::ServiceRequest::try_from(PageOpenResponse(
                Some(nav.request_id),
                Err("navigation snapshot superseded by a newer page".to_string()),
            )) {
                commands.write_message(response);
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
                && let Some(clock) = clock.as_deref()
            {
                let remaining = timeout_threshold.saturating_sub(elapsed_dur);
                commands
                    .entity(entity)
                    .insert(Deadline::<NavSnapshotDeadline>::from((clock, remaining)));
            }
            continue;
        }
        if loading {
            nav.saw_loading = true;
        }
        let settled = nav.saw_loading && !loading;
        let assume_instant = !nav.saw_loading && elapsed_dur >= instant_threshold;
        if !alive || ready && (settled || assume_instant) || timed_out {
            commands.write_message(BrowserSnapshotRequest {
                request_id: nav.request_id,
                pane: nav.pane.clone(),
                webview: Some(nav.webview),
            });
            commands
                .entity(entity)
                .remove::<(PendingNavigationSnapshot, Deadline<NavSnapshotDeadline>)>()
                .insert(NavigationSnapshotRoute {
                    request_id: nav.request_id,
                });
        } else if let Some(clock) = clock.as_deref() {
            let target = if !nav.saw_loading && elapsed_dur < instant_threshold {
                instant_threshold
            } else {
                timeout_threshold
            };
            let desired = clock.deadline(target.saturating_sub(elapsed_dur));
            if deadline.is_none_or(|current| current.at > desired) {
                commands
                    .entity(entity)
                    .insert(Deadline::<NavSnapshotDeadline>::from(desired));
            }
        }
    }
}
