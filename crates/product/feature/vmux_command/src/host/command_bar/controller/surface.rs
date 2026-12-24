use bevy_app::prelude::*;
use bevy_cef::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use std::time::Instant;
use vmux_api::command_bar::{
    CommandBarReadyEvent, CommandBarRenderedEvent, CommandBarSizeEvent, DeactivateRequest,
};
use vmux_ecs::KeyboardOwner;
use vmux_ecs::launcher::{RendersLauncherPanel, RestoreKeyboardToStack};
use vmux_ecs::time::Clock;
use vmux_flex::{Display, Node, Visibility};

use super::{
    CommandBarNativeSize, CommandBarOpenedOnce, CommandBarPanelClose, CommandBarReady,
    CommandBarRecreating, CommandBarRenderedOpen, CommandBarReveal, ControllerSet,
    PendingCommandBarReveal,
};
use crate::CommandBar;
use crate::host::command_bar::CommandBarDismiss;
use crate::host::snapshot::CommandBarWorkspaceSnapshot;

pub(super) struct SurfacePlugin;

impl Plugin for SurfacePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(deactivate)
            .add_observer(close)
            .add_observer(ready)
            .add_observer(rendered)
            .add_observer(resize)
            .add_systems(Update, retry.after(ControllerSet::Open));
    }
}

#[derive(SystemParam)]
struct CommandBarBrowsers<'w, 's> {
    browsers: Option<NonSend<'w, Browsers>>,
    bars: Query<'w, 's, (), With<CommandBar>>,
}

impl CommandBarBrowsers<'_, '_> {
    fn focus_input(&self, webview: Entity) {
        let _ = &self.bars;
        let Some(browsers) = self.browsers.as_deref() else {
            return;
        };
        browsers.set_windowed_focus(&webview, true);
        browsers.execute_js(
            &webview,
            "const input = document.getElementById('command-bar-input'); if (input) { input.focus({ preventScroll: true }); }",
        );
    }

    fn can_emit_to(&self, webview: Entity) -> bool {
        self.bars.contains(webview)
            && self
                .browsers
                .as_deref()
                .is_some_and(|browsers| browsers.can_emit_to(&webview))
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
    commands.trigger(CommandBarDismiss::new(webview, false));
}

fn close(
    trigger: On<CommandBarDismiss>,
    panels: Query<(), With<RendersLauncherPanel>>,
    workspace: Single<&CommandBarWorkspaceSnapshot>,
    mut bars: Query<
        (
            Entity,
            &mut Node,
            &mut Visibility,
            Has<WebviewNativeOverlay>,
        ),
        With<CommandBar>,
    >,
    mut restore_keyboard: MessageWriter<RestoreKeyboardToStack>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    if panels.contains(webview) {
        commands.trigger(CommandBarPanelClose { layout: webview });
    }
    if let Ok((modal_e, mut node, mut visibility, native_overlay)) = bars.single_mut() {
        if native_overlay {
            node.display = Display::Flex;
            *visibility = Visibility::Visible;
        } else {
            node.display = Display::None;
            *visibility = Visibility::Hidden;
        }
        commands
            .entity(modal_e)
            .remove::<KeyboardOwner>()
            .remove::<CommandBarRenderedOpen>()
            .remove::<PendingCommandBarReveal>()
            .remove::<CommandBarRecreating>();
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
        && pending.open_id.is_open()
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

fn rendered(
    trigger: On<vmux_ecs::UiEvent<CommandBarRenderedEvent>>,
    browsers: CommandBarBrowsers,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    browsers.focus_input(webview);
    commands.entity(webview).insert((
        CommandBarRenderedOpen(trigger.event().payload.open_id),
        CommandBarOpenedOnce,
    ));
}

fn resize(
    trigger: On<vmux_ecs::UiEvent<CommandBarSizeEvent>>,
    browsers: CommandBarBrowsers,
    state: Query<(
        &Visibility,
        Option<&PendingCommandBarReveal>,
        Option<&CommandBarNativeSize>,
        Has<WebviewWindowed>,
    )>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok((visibility, pending_reveal, current_size, native_windowed)) = state.get(webview) else {
        return;
    };
    if *visibility == Visibility::Hidden
        && !pending_reveal.is_some_and(CommandBarReveal::accepts_size)
    {
        return;
    }
    let payload = trigger.event().payload;
    if native_windowed
        && let Some(open_id) = pending_reveal
            .filter(|pending| pending.open_id.is_open())
            .map(|pending| pending.open_id)
    {
        browsers.focus_input(webview);
        commands
            .entity(webview)
            .insert((CommandBarRenderedOpen(open_id), CommandBarOpenedOnce));
    }
    if current_size.is_some_and(|size| {
        size.width == payload.width.max(1) as f32
            && size.height == payload.height.max(1) as f32
            && size.shell_left == payload.shell_left as f32
            && size.shell_top == payload.shell_top as f32
            && size.shell_width == payload.shell_width.max(1) as f32
            && size.shell_height == payload.shell_height.max(1) as f32
    }) {
        return;
    }
    commands.entity(webview).insert(CommandBarNativeSize {
        width: payload.width.max(1) as f32,
        height: payload.height.max(1) as f32,
        shell_left: payload.shell_left as f32,
        shell_top: payload.shell_top as f32,
        shell_width: payload.shell_width.max(1) as f32,
        shell_height: payload.shell_height.max(1) as f32,
    });
}

fn retry(
    mut commands: Commands,
    browsers: CommandBarBrowsers,
    clock: Option<Res<Clock>>,
    mut query: Query<
        (
            Entity,
            &mut PendingCommandBarReveal,
            Option<&CommandBarRenderedOpen>,
            Has<CommandBarRecreating>,
        ),
        With<CommandBar>,
    >,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, mut pending, rendered, recreating) in &mut query {
        if recreating {
            continue;
        }
        let rendered_open_id = rendered.map(|rendered| rendered.0);
        let Some(payload) = pending.payload.as_ref() else {
            continue;
        };
        if !CommandBarReveal::should_retry(&pending, rendered_open_id) {
            pending.last_retry = None;
            continue;
        }
        if !browsers.can_emit_to(entity) {
            continue;
        }
        if pending
            .last_retry
            .is_some_and(|last| now.duration_since(last) < CommandBarReveal::OPEN_RETRY_INTERVAL)
        {
            continue;
        }
        commands.trigger(vmux_ecs::UiStateWrite::<
            vmux_api::command_bar::CommandBarUiState,
        >::from_event(entity, payload));
        pending.started_at.get_or_insert(now);
        pending.last_retry = Some(now);
    }
}
