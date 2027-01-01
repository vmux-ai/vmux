use std::time::Instant;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{
    CommandBarReadyEvent, CommandBarRenderedEvent, CommandBarSizeEvent, CommandBarUiState,
    DeactivateRequest,
};
use vmux_ecs::KeyboardOwner;
use vmux_ecs::time::Clock;
use vmux_layout::{CloseOverlay, OverlayOpen, OverlayPreviousFocus, ResizeOverlay};
use vmux_manifest::command::{
    CommandBar, CommandBarDismiss, CommandBarEmitReady, CommandBarFocusRequested,
    CommandBarNativeSize, CommandBarSet, CommandBarWindowed, PendingCommandBarReveal,
    RendersLauncherPanel, RestoreKeyboardToStack,
};

use super::{
    CommandBarOpenedOnce, CommandBarPanelClose, CommandBarReady, CommandBarRecreating,
    CommandBarRenderedOpen, OPEN_RETRY_INTERVAL,
};
use crate::host::snapshot::CommandBarWorkspaceSnapshot;

pub(super) struct SurfacePlugin;

impl Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(deactivate)
            .add_observer(close)
            .add_observer(ready)
            .add_observer(rendered)
            .add_observer(resize)
            .add_systems(Update, retry.after(CommandBarSet::Open));
    }
}

fn deactivate(
    trigger: On<vmux_ecs::UiEvent<DeactivateRequest>>,
    panels: Query<(), With<RendersLauncherPanel>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    if panels.contains(webview) {
        commands.trigger(CommandBarPanelClose { layout: webview });
    }
    commands.trigger(CommandBarDismiss {
        webview,
        restore_keyboard: false,
    });
}

fn close(
    trigger: On<CommandBarDismiss>,
    panels: Query<(), With<RendersLauncherPanel>>,
    workspace: Single<&CommandBarWorkspaceSnapshot>,
    bars: Query<Entity, With<CommandBar>>,
    mut close_overlays: MessageWriter<CloseOverlay>,
    mut restore_keyboard: MessageWriter<RestoreKeyboardToStack>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    if panels.contains(webview) {
        commands.trigger(CommandBarPanelClose { layout: webview });
    }
    if let Ok(modal_e) = bars.single() {
        commands
            .entity(modal_e)
            .remove::<KeyboardOwner>()
            .remove::<CommandBarRenderedOpen>()
            .remove::<PendingCommandBarReveal>()
            .remove::<CommandBarRecreating>()
            .remove::<OverlayPreviousFocus>();
        close_overlays.write(CloseOverlay { overlay: modal_e });
    }
    if trigger.event().restore_keyboard
        && let Some(stack) = workspace.stack
    {
        restore_keyboard.write(RestoreKeyboardToStack { stack });
    }
}

fn ready(
    trigger: On<vmux_ecs::UiEvent<CommandBarReadyEvent>>,
    mut pending_q: Query<&mut PendingCommandBarReveal>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    if let Ok(mut pending) = pending_q.get_mut(webview)
        && bool::from(pending.open_id)
        && pending.started_at.is_none()
    {
        let now = clock
            .as_deref()
            .map_or_else(Instant::now, |clock| clock.now());
        pending.started_at = Some(now);
    }
    commands
        .entity(webview)
        .insert(CommandBarReady)
        .remove::<CommandBarRecreating>();
}

fn rendered(trigger: On<vmux_ecs::UiEvent<CommandBarRenderedEvent>>, mut commands: Commands) {
    let webview = trigger.event().page;
    commands.trigger(CommandBarFocusRequested { target: webview });
    commands.entity(webview).insert((
        CommandBarRenderedOpen(trigger.event().payload.open_id),
        CommandBarOpenedOnce,
    ));
}

fn resize(
    trigger: On<vmux_ecs::UiEvent<CommandBarSizeEvent>>,
    state: Query<(
        &OverlayOpen,
        Option<&PendingCommandBarReveal>,
        Option<&CommandBarNativeSize>,
        Has<CommandBarWindowed>,
    )>,
    mut resize_overlays: MessageWriter<ResizeOverlay>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok((overlay_open, pending_reveal, current_size, native_windowed)) = state.get(webview)
    else {
        return;
    };
    let visible = overlay_open.0 && pending_reveal.is_none();
    if !visible
        && !pending_reveal
            .is_some_and(|pending| bool::from(pending.open_id) && pending.payload.is_some())
    {
        return;
    }
    let payload = trigger.event().payload;
    if native_windowed
        && let Some(open_id) = pending_reveal
            .filter(|pending| bool::from(pending.open_id))
            .map(|pending| pending.open_id)
    {
        commands.trigger(CommandBarFocusRequested { target: webview });
        commands
            .entity(webview)
            .insert((CommandBarRenderedOpen(open_id), CommandBarOpenedOnce));
    }
    let width = payload.width.max(1) as f32;
    let height = payload.height.max(1) as f32;
    let shell_left = payload.shell_left as f32;
    let shell_top = payload.shell_top as f32;
    let shell_width = payload.shell_width.max(1) as f32;
    let shell_height = payload.shell_height.max(1) as f32;
    if current_size.is_some_and(|size| {
        size.width == width
            && size.height == height
            && size.shell_left == shell_left
            && size.shell_top == shell_top
            && size.shell_width == shell_width
            && size.shell_height == shell_height
    }) {
        return;
    }
    commands.entity(webview).insert(CommandBarNativeSize {
        width,
        height,
        shell_left,
        shell_top,
        shell_width,
        shell_height,
    });
    resize_overlays.write(ResizeOverlay {
        overlay: webview,
        width,
        height,
    });
}

fn retry(
    mut commands: Commands,
    clock: Option<Res<Clock>>,
    mut query: Populated<
        (
            Entity,
            &mut PendingCommandBarReveal,
            Option<&CommandBarRenderedOpen>,
            Has<CommandBarRecreating>,
            Has<CommandBarEmitReady>,
        ),
        With<CommandBar>,
    >,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, mut pending, rendered, recreating, emit_ready) in &mut query {
        if recreating {
            continue;
        }
        let rendered_open_id = rendered.map(|rendered| rendered.0);
        let Some(payload) = pending.payload.as_ref() else {
            continue;
        };
        if !bool::from(pending.open_id) || rendered_open_id == Some(pending.open_id) {
            pending.last_retry = None;
            continue;
        }
        if !emit_ready {
            continue;
        }
        if pending
            .last_retry
            .is_some_and(|last| now.duration_since(last) < OPEN_RETRY_INTERVAL)
        {
            continue;
        }
        commands.trigger(vmux_ecs::UiStateWrite::<CommandBarUiState>::from_event(
            entity, payload,
        ));
        pending.started_at.get_or_insert(now);
        pending.last_retry = Some(now);
    }
}
