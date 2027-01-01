use attach::{ErrorPageAttachment, PageAttachPlugin};
use bevy_app::prelude::*;
use bevy_ecs::entity::EntityHashMap;
use bevy_ecs::prelude::*;
use bevy_ecs::relationship::Relationship;
use bevy_time::prelude::*;
use resolve::PageResolvePlugin;
use std::time::{Duration, Instant};
use vmux_api::VmuxRoute;
use vmux_cef::prelude::{RequestReload, WebviewRendererTerminatedReceiver};
use vmux_contract::layout::stack::Stack;
use vmux_contract::layout::surface::StackSurface;
use vmux_contract::layout::tab::Retiring;
use vmux_contract::store::PageRestore;
use vmux_contract::{
    CefPageAttachRequest, PageNavigation, PageOpenError, PageOpenHandled, PageOpenTask,
};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{DomainSet, PageMetadata, PageOpenRequest, PageOpenSet, PipelinePlugin};

use crate::host::{
    PageOpenAwaitSnapshot, PageOpenResponse, PendingNavigationSnapshot, PendingNavigationUpdate,
};

pub(crate) mod attach;
mod resolve;

struct PageOpenDeadline;

struct RendererRecoveryDeadline;

pub(crate) struct PagePlugin;

impl Plugin for PagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            DeadlinePlugin::<PageOpenDeadline>::default(),
            DeadlinePlugin::<RendererRecoveryDeadline>::default(),
        ))
        .add_message::<vmux_transport::ServiceRequest>()
        .add_message::<PageOpenRequest>()
        .add_message::<CefPageAttachRequest>()
        .add_message::<PendingNavigationUpdate>()
        .configure_sets(
            Update,
            (
                PageOpenSet::ResolveTarget,
                PageOpenSet::HandleKnownPages,
                PageOpenSet::Fallback,
                PageOpenSet::Respond,
            )
                .chain()
                .in_set(DomainSet::Reconcile),
        )
        .add_plugins((PageResolvePlugin, PageAttachPlugin))
        .add_systems(Update, respond_open_tasks.in_set(PageOpenSet::Respond))
        .add_systems(Update, recover_renderers.before(PageOpenSet::Fallback))
        .add_systems(
            Update,
            apply_pending_navigation
                .in_set(crate::BrowserSystemSet::ApplyPendingNavigation)
                .after(PageOpenSet::Respond)
                .after(crate::BrowserSystemSet::Navigate),
        );
    }
}

#[derive(Component)]
struct RendererRecovery {
    attempts: u8,
    last_failure: Instant,
    retry_at: Option<Instant>,
    exhausted: bool,
}

impl RendererRecovery {
    const MAX_ATTEMPTS: u8 = 3;
    const RESET_AFTER: Duration = Duration::from_secs(30);
    const RETRY_BASE: Duration = Duration::from_millis(250);
}

impl From<(Option<&RendererRecovery>, Instant)> for RendererRecovery {
    fn from((previous, now): (Option<&RendererRecovery>, Instant)) -> Self {
        let attempts = previous
            .filter(|recovery| {
                now.saturating_duration_since(recovery.last_failure) < Self::RESET_AFTER
            })
            .map_or(1, |recovery| recovery.attempts.saturating_add(1));
        let exhausted = attempts > Self::MAX_ATTEMPTS;
        let retry_at = if exhausted {
            None
        } else {
            let multiplier = 1u32 << attempts.saturating_sub(1);
            now.checked_add(Self::RETRY_BASE.saturating_mul(multiplier))
        };
        Self {
            attempts,
            last_failure: now,
            retry_at,
            exhausted,
        }
    }
}

fn recover_renderers(
    If(receiver): If<Res<WebviewRendererTerminatedReceiver>>,
    recoveries: Query<(
        Entity,
        &RendererRecovery,
        Has<Deadline<RendererRecoveryDeadline>>,
    )>,
    parents: Query<&ChildOf>,
    stacks: Query<(), (With<Stack>, Without<Retiring>)>,
    metadata: Query<&PageMetadata>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    let mut terminated = EntityHashMap::default();
    while let Some(event) = receiver.0.try_recv() {
        terminated.insert(event.webview, event);
    }
    for (webview, event) in terminated {
        let previous = recoveries
            .get(webview)
            .ok()
            .map(|(_, recovery, _)| recovery);
        if previous.is_some_and(|recovery| recovery.exhausted) {
            continue;
        }
        let recovery = RendererRecovery::from((previous, now));
        let retry_at = recovery.retry_at;
        let exhausted = recovery.exhausted;
        let Ok(mut webview_commands) = commands.get_entity(webview) else {
            continue;
        };
        webview_commands.try_insert(recovery);
        if exhausted {
            webview_commands.try_remove::<Deadline<RendererRecoveryDeadline>>();
            let Ok(parent) = parents.get(webview) else {
                continue;
            };
            if !stacks.contains(parent.parent()) {
                continue;
            }
            let url = metadata
                .get(webview)
                .map(|metadata| metadata.url.as_str())
                .unwrap_or_default();
            let message = format!(
                "CEF renderer terminated repeatedly (status {}, code {}): {}",
                event.status, event.error_code, event.error
            );
            commands.spawn(ErrorPageAttachment::from((
                parent.parent(),
                url,
                message.as_str(),
            )));
            continue;
        }
        if let Some(retry_at) = retry_at {
            webview_commands.try_insert(Deadline::<RendererRecoveryDeadline>::from(retry_at));
        }
    }

    for (webview, recovery, has_deadline) in &recoveries {
        let Some(retry_at) = recovery.retry_at else {
            continue;
        };
        if retry_at > now {
            if !has_deadline {
                commands
                    .entity(webview)
                    .try_insert(Deadline::<RendererRecoveryDeadline>::from(retry_at));
            }
            continue;
        }
        commands.trigger(RequestReload { webview });
        commands
            .entity(webview)
            .try_remove::<Deadline<RendererRecoveryDeadline>>()
            .try_insert(RendererRecovery {
                attempts: recovery.attempts,
                last_failure: recovery.last_failure,
                retry_at: None,
                exhausted: false,
            });
    }
}

fn apply_pending_navigation(
    mut updates: PopulatedMessageReader<PendingNavigationUpdate>,
    existing: Query<(Entity, &PendingNavigationSnapshot)>,
    mut commands: Commands,
    mut service_requests: MessageWriter<vmux_transport::ServiceRequest>,
) {
    let mut pending = existing
        .iter()
        .map(|(entity, operation)| (operation.webview, (entity, operation.clone())))
        .collect::<EntityHashMap<_>>();
    for update in updates.read() {
        if let Some((entity, displaced)) = pending.remove(&update.webview) {
            commands.entity(entity).despawn();
            if let Ok(response) = vmux_transport::ServiceRequest::try_from(PageOpenResponse(
                Some(displaced.request_id),
                Err("navigation snapshot superseded by a newer request".to_string()),
            )) {
                service_requests.write(response);
            }
        }
        if let Some(next) = update.pending.clone() {
            let entity = commands.spawn(next.clone()).id();
            pending.insert(update.webview, (entity, next));
        }
    }
}

fn respond_open_tasks(
    tasks: Populated<
        (
            Entity,
            &PageOpenTask,
            Option<&PageOpenError>,
            Option<&PageOpenAwaitSnapshot>,
            Has<Deadline<PageOpenDeadline>>,
        ),
        With<PageOpenHandled>,
    >,
    real_time: Option<Res<Time<Real>>>,
    virtual_time: Option<Res<Time>>,
    clock: Option<Res<Clock>>,
    surfaces: StackSurface,
    stacks: Query<(&PageNavigation, Option<&ChildOf>)>,
    mut commands: Commands,
) {
    let now = real_time
        .as_deref()
        .map(Time::elapsed)
        .or_else(|| virtual_time.as_deref().map(Time::elapsed))
        .unwrap_or_default();
    for (entity, task, error, await_snapshot, has_deadline) in &tasks {
        let stack_entry = stacks.get(task.stack).ok();
        let current = stack_entry.is_some_and(|(navigation, _)| navigation.0 == task.id);
        if !current {
            if let Ok(response) = vmux_transport::ServiceRequest::try_from(PageOpenResponse(
                task.request_id,
                Err("page open superseded by a newer request".to_string()),
            )) {
                commands.write_message(response);
            }
            commands.entity(entity).despawn();
            continue;
        }
        commands.entity(task.stack).remove::<PageRestore>();
        if let Some(error) = error {
            if let Ok(response) = vmux_transport::ServiceRequest::try_from(PageOpenResponse(
                task.request_id,
                Err(error.message.clone()),
            )) {
                commands.write_message(response);
            }
            commands.entity(entity).despawn();
            continue;
        }
        let Some(await_snapshot) = await_snapshot else {
            if let Ok(response) =
                vmux_transport::ServiceRequest::try_from(PageOpenResponse(task.request_id, Ok(())))
            {
                commands.write_message(response);
            }
            commands.entity(entity).despawn();
            continue;
        };
        let webview = surfaces.incoming_for(task.stack, task.id);
        if let (Some(webview), Some(request_id)) = (webview, task.request_id) {
            let pane = stack_entry
                .and_then(|(_, child_of)| child_of)
                .map(|child_of| child_of.get().to_bits().to_string());
            commands.write_message(PendingNavigationUpdate {
                webview,
                pending: Some(PendingNavigationSnapshot {
                    webview,
                    request_id,
                    started: await_snapshot.started,
                    saw_loading: false,
                    pane,
                    stack: Some(task.stack),
                    navigation: Some(task.id),
                }),
            });
            commands.entity(entity).despawn();
        } else if now.saturating_sub(await_snapshot.started) >= Duration::from_secs(10) {
            let outcome = if VmuxRoute::try_from(task.url.as_str()).is_ok()
                && surfaces.current(task.stack).is_some()
            {
                Ok(())
            } else {
                Err("page opened without a snapshot-capable webview".to_string())
            };
            if let Ok(response) =
                vmux_transport::ServiceRequest::try_from(PageOpenResponse(task.request_id, outcome))
            {
                commands.write_message(response);
            }
            commands.entity(entity).despawn();
        } else if !has_deadline && let Some(clock) = clock.as_deref() {
            let elapsed = now.saturating_sub(await_snapshot.started);
            let remaining = Duration::from_secs(10).saturating_sub(elapsed);
            commands
                .entity(entity)
                .insert(Deadline::<PageOpenDeadline>::from((clock, remaining)));
        }
    }
}

#[cfg(test)]
mod tests;
