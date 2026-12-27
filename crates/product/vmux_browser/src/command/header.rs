use bevy::prelude::*;
use vmux_cef::prelude::{HostWindow, RequestReload, RequestReloadIgnoreCache};
use vmux_ecs::{UiEvent, UiStateWrite, page::PageReady};
use vmux_feature::command::CommandInvocation;
use vmux_layout::{
    LayoutCef, ReloadRevision,
    event::{
        HeaderAddressFocusRequest, HeaderBackRequest, HeaderForwardRequest,
        HeaderPrivacyMaskToggleRequest, HeaderReloadRequest, HeaderStopRequest,
    },
    hosted_page::StackSurface,
    stack::FocusedStack,
    state::LayoutUiState,
    window::WindowScope,
};

pub(super) struct HeaderCommandPlugin;

impl Plugin for HeaderCommandPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(back)
            .add_observer(forward)
            .add_observer(reload)
            .add_observer(stop)
            .add_observer(focus_address)
            .add_observer(toggle_privacy_mask)
            .add_observer(notify_reload)
            .add_observer(notify_hard_reload);
    }
}

fn toggle_privacy_mask(
    trigger: On<UiEvent<HeaderPrivacyMaskToggleRequest>>,
    focus: FocusedStack,
    surfaces: StackSurface,
    scope: WindowScope,
    masked: Query<(), With<vmux_ecs::browser::SensitivePaneMask>>,
    mut commands: Commands,
) {
    let Some(owner) = focus
        .stack
        .and_then(|stack| surfaces.incoming(stack).or_else(|| surfaces.current(stack)))
    else {
        return;
    };
    if !scope.contains(trigger.event_target(), owner) {
        return;
    }
    if masked.contains(owner) {
        commands
            .entity(owner)
            .remove::<vmux_ecs::browser::SensitivePaneMask>();
    } else {
        commands
            .entity(owner)
            .insert(vmux_ecs::browser::SensitivePaneMask);
    }
}

fn back(
    trigger: On<UiEvent<HeaderBackRequest>>,
    mut command_invocations: MessageWriter<CommandInvocation>,
) {
    command_invocations.write(CommandInvocation::new(
        trigger.event_target(),
        "browser_prev_page",
    ));
}

fn forward(
    trigger: On<UiEvent<HeaderForwardRequest>>,
    mut command_invocations: MessageWriter<CommandInvocation>,
) {
    command_invocations.write(CommandInvocation::new(
        trigger.event_target(),
        "browser_next_page",
    ));
}

fn reload(
    trigger: On<UiEvent<HeaderReloadRequest>>,
    mut command_invocations: MessageWriter<CommandInvocation>,
) {
    command_invocations.write(CommandInvocation::new(
        trigger.event_target(),
        "browser_reload",
    ));
}

fn stop(
    trigger: On<UiEvent<HeaderStopRequest>>,
    mut command_invocations: MessageWriter<CommandInvocation>,
) {
    command_invocations.write(CommandInvocation::new(
        trigger.event_target(),
        "browser_stop",
    ));
}

fn focus_address(
    trigger: On<UiEvent<HeaderAddressFocusRequest>>,
    mut command_invocations: MessageWriter<CommandInvocation>,
) {
    command_invocations.write(CommandInvocation::new(
        trigger.event_target(),
        "command_bar_edit_page",
    ));
}

fn notify_reload(
    _trigger: On<RequestReload>,
    mut layouts: Query<
        (Entity, &HostWindow, &mut ReloadRevision),
        (With<LayoutCef>, With<PageReady>),
    >,
    focused_window: vmux_layout::window::FocusedWindow,
    mut commands: Commands,
) {
    let Some((cef_e, mut revision)) = focused_window.entity().and_then(|window| {
        layouts
            .iter_mut()
            .find_map(|(entity, host, revision)| (host.0 == window).then_some((entity, revision)))
    }) else {
        return;
    };
    revision.0 = revision.0.wrapping_add(1).max(1);
    let effect = vmux_layout::event::ReloadEffect {
        revision: revision.0,
    };
    commands.trigger(UiStateWrite::<LayoutUiState>::from_event(cef_e, &effect));
}

fn notify_hard_reload(
    _trigger: On<RequestReloadIgnoreCache>,
    mut layouts: Query<
        (Entity, &HostWindow, &mut ReloadRevision),
        (With<LayoutCef>, With<PageReady>),
    >,
    focused_window: vmux_layout::window::FocusedWindow,
    mut commands: Commands,
) {
    let Some((cef_e, mut revision)) = focused_window.entity().and_then(|window| {
        layouts
            .iter_mut()
            .find_map(|(entity, host, revision)| (host.0 == window).then_some((entity, revision)))
    }) else {
        return;
    };
    revision.0 = revision.0.wrapping_add(1).max(1);
    let effect = vmux_layout::event::ReloadEffect {
        revision: revision.0,
    };
    commands.trigger(UiStateWrite::<LayoutUiState>::from_event(cef_e, &effect));
}
