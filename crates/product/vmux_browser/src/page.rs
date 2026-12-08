use attach::{ErrorPageAttachment, PageAttachPlugin};
use bevy::ecs::relationship::Relationship;
use bevy::prelude::*;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use bevy_cef::prelude::{RequestReload, WebviewRendererTerminatedReceiver};
use resolve::PageResolvePlugin;
use vmux_command::ReadCommandRequests;
use vmux_ecs::store::PageRestore;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin, TimePlugin};
use vmux_ecs::{
    CefPageAttachRequest, PageMetadata, PageNavigation, PageOpenError, PageOpenHandled,
    PageOpenRequest, PageOpenSet, PageOpenTask,
};

use crate::host::{
    PageOpenAwaitSnapshot, PageOpenResponse, PendingNavigationSnapshot, PendingNavigationUpdate,
};

mod attach;
mod resolve;

struct PageOpenDeadline;

pub(crate) struct PagePlugin;

impl Plugin for PagePlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<TimePlugin>() {
            app.add_plugins(TimePlugin);
        }
        app.add_plugins(DeadlinePlugin::<PageOpenDeadline>::default())
            .add_message::<vmux_ecs::service::ServiceRequest>()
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
                    .after(ReadCommandRequests),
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
    last_failure: std::time::Instant,
    retry_at: Option<std::time::Instant>,
    exhausted: bool,
}

impl RendererRecovery {
    const MAX_ATTEMPTS: u8 = 3;
    const RESET_AFTER: std::time::Duration = std::time::Duration::from_secs(30);
    const RETRY_BASE: std::time::Duration = std::time::Duration::from_millis(250);

    fn after(previous: Option<&Self>, now: std::time::Instant) -> Self {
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
    receiver: Option<Res<WebviewRendererTerminatedReceiver>>,
    recoveries: Query<(Entity, &RendererRecovery)>,
    parents: Query<&ChildOf>,
    metadata: Query<&PageMetadata>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let Some(receiver) = receiver else {
        return;
    };
    let now = std::time::Instant::now();
    let mut terminated = bevy::ecs::entity::EntityHashMap::default();
    while let Ok(event) = receiver.0.try_recv() {
        terminated.insert(event.webview, event);
    }
    for (webview, event) in terminated {
        let previous = recoveries.get(webview).ok().map(|(_, recovery)| recovery);
        if previous.is_some_and(|recovery| recovery.exhausted) {
            continue;
        }
        let recovery = RendererRecovery::after(previous, now);
        let retry_at = recovery.retry_at;
        let exhausted = recovery.exhausted;
        let Ok(mut webview_commands) = commands.get_entity(webview) else {
            continue;
        };
        webview_commands.try_insert(recovery);
        if exhausted {
            let Ok(parent) = parents.get(webview) else {
                continue;
            };
            let url = metadata
                .get(webview)
                .map(|metadata| metadata.url.as_str())
                .unwrap_or_default();
            let message = format!(
                "CEF renderer terminated repeatedly (status {}, code {}): {}",
                event.status, event.error_code, event.error
            );
            commands.spawn(ErrorPageAttachment::failed(parent.parent(), url, &message));
            continue;
        }
        let (Some(retry_at), Some(proxy)) = (retry_at, proxy.as_deref()) else {
            continue;
        };
        let proxy = (**proxy).clone();
        std::thread::spawn(move || {
            std::thread::sleep(retry_at.saturating_duration_since(std::time::Instant::now()));
            let _ = proxy.send_event(WinitUserEvent::WakeUp);
        });
    }

    for (webview, recovery) in &recoveries {
        if recovery.retry_at.is_none_or(|retry_at| retry_at > now) {
            continue;
        }
        commands.trigger(RequestReload { webview });
        commands.entity(webview).try_insert(RendererRecovery {
            attempts: recovery.attempts,
            last_failure: recovery.last_failure,
            retry_at: None,
            exhausted: false,
        });
    }
}

fn apply_pending_navigation(
    mut updates: MessageReader<PendingNavigationUpdate>,
    existing: Query<(Entity, &PendingNavigationSnapshot)>,
    mut commands: Commands,
    mut service_requests: MessageWriter<vmux_ecs::service::ServiceRequest>,
) {
    let mut pending = existing
        .iter()
        .map(|(entity, operation)| (operation.webview, (entity, operation.clone())))
        .collect::<bevy::ecs::entity::EntityHashMap<_>>();
    for update in updates.read() {
        if let Some((entity, displaced)) = pending.remove(&update.webview) {
            commands.entity(entity).despawn();
            if let Some(response) = PageOpenResponse::from_result(
                Some(displaced.request_id),
                Err("navigation snapshot superseded by a newer request".to_string()),
            ) {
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
    tasks: Query<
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
    surfaces: vmux_layout::hosted_page::StackSurface,
    navigations: Query<&PageNavigation>,
    child_of: Query<&ChildOf>,
    mut pending_navigation: MessageWriter<PendingNavigationUpdate>,
    mut commands: Commands,
    mut service_requests: MessageWriter<vmux_ecs::service::ServiceRequest>,
) {
    let now = real_time
        .as_deref()
        .map(|time| time.elapsed())
        .or_else(|| virtual_time.as_deref().map(|time| time.elapsed()))
        .unwrap_or_default();
    for (entity, task, error, await_snapshot, has_deadline) in &tasks {
        let current = navigations
            .get(task.stack)
            .is_ok_and(|navigation| navigation.matches(task.id));
        if !current {
            if let Some(response) = PageOpenResponse::from_result(
                task.request_id,
                Err("page open superseded by a newer request".to_string()),
            ) {
                service_requests.write(response);
            }
            commands.entity(entity).despawn();
            continue;
        }
        commands.entity(task.stack).remove::<PageRestore>();
        if let Some(error) = error {
            if let Some(response) =
                PageOpenResponse::from_result(task.request_id, Err(error.message.clone()))
            {
                service_requests.write(response);
            }
            commands.entity(entity).despawn();
            continue;
        }
        let Some(await_snapshot) = await_snapshot else {
            if let Some(response) = PageOpenResponse::from_result(task.request_id, Ok(())) {
                service_requests.write(response);
            }
            commands.entity(entity).despawn();
            continue;
        };
        let webview = surfaces.incoming_for(task.stack, task.id);
        if let (Some(webview), Some(request_id)) = (webview, task.request_id) {
            let pane = child_of
                .get(task.stack)
                .ok()
                .map(|child_of| child_of.get().to_bits().to_string());
            pending_navigation.write(PendingNavigationUpdate::for_page_open(
                webview,
                request_id,
                await_snapshot.started,
                pane,
                task.stack,
                task.id,
            ));
            commands.entity(entity).despawn();
        } else if now.saturating_sub(await_snapshot.started) >= std::time::Duration::from_secs(10) {
            let outcome = if vmux_api::VmuxRoute::parse(&task.url).is_some()
                && surfaces.current(task.stack).is_some()
            {
                Ok(())
            } else {
                Err("page opened without a snapshot-capable webview".to_string())
            };
            if let Some(response) = PageOpenResponse::from_result(task.request_id, outcome) {
                service_requests.write(response);
            }
            commands.entity(entity).despawn();
        } else if !has_deadline && let Some(clock) = clock.as_deref() {
            let elapsed = now.saturating_sub(await_snapshot.started);
            let remaining = std::time::Duration::from_secs(10).saturating_sub(elapsed);
            commands
                .entity(entity)
                .insert(Deadline::<PageOpenDeadline>::after(clock, remaining));
        }
    }
}

#[cfg(test)]
mod tests;
