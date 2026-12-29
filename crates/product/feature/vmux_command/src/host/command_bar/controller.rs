use crate::CommandBar;
use crate::host::command_bar::panel::CommandBarPanelActive;
use crate::host::snapshot::CommandBarWorkspaceSnapshot;
use crate::{CommandBarDismiss, CommandBarOpenRequest, ReadCommandRequests};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_window::Window;
use std::time::{Duration, Instant};
use vmux_api::command_bar::{
    CommandBarOpenEvent, CommandBarReadyEvent, CommandBarRenderedEvent, CommandBarSizeEvent,
    CommandBarUiState, DeactivateRequest, DismissRequest, OpenId,
};
use vmux_cef::prelude::*;
pub use vmux_contract::command_bar::{CommandBarNativeSize, PendingCommandBarReveal};
use vmux_contract::launcher::{
    LauncherDismissRequest, RendersLauncherPanel, RestoreKeyboardToStack,
};
use vmux_ecs::page::HostsPage;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{CommandSet, DomainSet, KeyboardOwner, PageMetadata, PipelinePlugin, UiStateWrite};
use vmux_flex::prelude::*;

use requests::{
    CommandBarCommandsRequest, CommandBarEditPageRequest, CommandBarOpenIntent,
    CommandBarPathRequest, CommandBarToggleRequest, DismissOnCloseRequest,
    DismissOnNavigateRequest, ProjectCommandBarOpen, RequestsPlugin,
};

mod requests;
mod surface;
#[cfg(test)]
mod tests;

struct CommandBarRevealTick;

pub(super) struct ControllerPlugin;

impl bevy_app::Plugin for ControllerPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CommandBarToggleRequest>()
            .add_plugins((
                PipelinePlugin,
                super::work_snapshot::WorkSnapshotPlugin,
                DeadlinePlugin::<CommandBarRevealTick>::default(),
                crate::CommandMessagePlugin {
                    registrations: &[
                        CommandBarToggleRequest::COMMAND_MESSAGE,
                        CommandBarEditPageRequest::COMMAND_MESSAGE,
                        CommandBarPathRequest::COMMAND_MESSAGE,
                        CommandBarCommandsRequest::COMMAND_MESSAGE,
                    ],
                },
            ))
            .add_message::<CommandBarEditPageRequest>()
            .add_message::<CommandBarPathRequest>()
            .add_message::<CommandBarCommandsRequest>()
            .add_message::<DismissOnCloseRequest>()
            .add_message::<DismissOnNavigateRequest>()
            .add_message::<CommandBarOpenRequest>()
            .add_message::<CommandBarOpenIntent>()
            .configure_sets(
                Update,
                (
                    CommandSet::WriteBarRequests.in_set(DomainSet::Domain),
                    ApplyCommandBarRequests
                        .in_set(DomainSet::Reconcile)
                        .in_set(ReadCommandRequests),
                )
                    .chain()
                    .in_set(CommandSet::ReadRequests),
            )
            .configure_sets(
                Update,
                (
                    WriteCommandBarRequests.in_set(CommandSet::WriteBarRequests),
                    ReadCommandRequests.in_set(CommandSet::ReadRequests),
                ),
            )
            .add_message::<LauncherDismissRequest>()
            .add_message::<vmux_contract::ContributedCommandChosen>()
            .add_message::<RestoreKeyboardToStack>()
            .add_plugins(vmux_ecs::UiIpcEventPlugin::<(
                DismissRequest,
                DeactivateRequest,
                CommandBarReadyEvent,
                CommandBarRenderedEvent,
                CommandBarSizeEvent,
            )>::default())
            .add_plugins((surface::SurfacePlugin, RequestsPlugin))
            .add_observer(dismiss)
            .add_observer(close_panel)
            .configure_sets(
                Update,
                (ControllerSet::ReadIntents, ControllerSet::Open)
                    .chain()
                    .in_set(ApplyCommandBarRequests)
                    .after(ControllerSet::Prewarm)
                    .after(vmux_contract::workspace::TabCommandSet)
                    .after(vmux_contract::workspace::StackCommandSet),
            )
            .add_systems(
                Update,
                prewarm
                    .in_set(ControllerSet::Prewarm)
                    .before(WebviewSet::CreateAndResize),
            )
            .add_systems(
                Update,
                open.in_set(ControllerSet::Open)
                    .after(vmux_contract::workspace::TabCommandSet)
                    .after(vmux_contract::workspace::StackCommandSet),
            )
            .add_systems(
                Update,
                dismiss_requested
                    .after(CommandSet::ReadRequests)
                    .before(vmux_contract::workspace::ComputeFocusSet)
                    .run_if(on_message::<LauncherDismissRequest>),
            )
            .add_systems(PostUpdate, reveal.chain().after(LayoutSystems::Layout))
            .add_systems(Update, schedule_reveal_tick.after(CommandSet::ReadRequests));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ControllerSet {
    Prewarm,
    ReadIntents,
    Open,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct WriteCommandBarRequests;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct ApplyCommandBarRequests;

#[derive(Component)]
struct CommandBarReady;

#[derive(Component)]
struct CommandBarRenderedOpen(OpenId);

#[derive(Component)]
struct CommandBarOpenedOnce;

#[derive(Component)]
struct CommandBarRecreating;

const REVEAL_FRAMES: u8 = 2;
const REVEAL_FALLBACK_FRAMES: u8 = 10;
const NATIVE_REVEAL_TIMEOUT: Duration = Duration::from_secs(2);
pub(super) const OPEN_RETRY_INTERVAL: Duration = Duration::from_millis(100);

#[derive(EntityEvent)]
struct CommandBarPanelClose {
    #[event_target]
    layout: Entity,
}

fn schedule_reveal_tick(
    pending: Populated<(
        Entity,
        &PendingCommandBarReveal,
        Has<Deadline<CommandBarRevealTick>>,
    )>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for (entity, reveal, has_deadline) in &pending {
        if reveal.open_id.is_open() {
            if !has_deadline && let Some(clock) = clock.as_deref() {
                commands
                    .entity(entity)
                    .insert(Deadline::<CommandBarRevealTick>::after(
                        clock,
                        Duration::from_millis(16),
                    ));
            }
        } else if has_deadline {
            commands
                .entity(entity)
                .remove::<Deadline<CommandBarRevealTick>>();
        }
    }
}

fn prewarm(
    mut commands: Commands,
    If(modal): If<
        Single<
            (
                Entity,
                &mut Node,
                &mut Visibility,
                Has<KeyboardOwner>,
                Has<PendingCommandBarReveal>,
                Has<WebviewNativeOverlay>,
            ),
            With<CommandBar>,
        >,
    >,
) {
    let (
        modal_e,
        mut modal_node,
        mut modal_vis,
        has_keyboard_target,
        pending_reveal,
        native_overlay,
    ) = modal.into_inner();
    if has_keyboard_target || pending_reveal {
        return;
    }
    modal_node.display = Display::Flex;
    *modal_vis = if native_overlay {
        Visibility::Visible
    } else {
        Visibility::Hidden
    };
    commands.entity(modal_e).insert(PendingCommandBarReveal {
        frames: 0,
        open_id: OpenId::NONE,
        payload: None,
        started_at: None,
        last_retry: None,
    });
}

fn open(
    mut intents: PopulatedMessageReader<CommandBarOpenIntent>,
    layouts: Query<
        (Entity, Has<CommandBarPanelActive>, Option<&HostWindow>),
        With<RendersLauncherPanel>,
    >,
    windows: Query<&Window>,
    children: Query<&Children>,
    metadata: Query<&PageMetadata, Or<(With<WebviewSource>, With<HostsPage>)>>,
    workspace: Query<&CommandBarWorkspaceSnapshot>,
    mut restore_keyboard: MessageWriter<RestoreKeyboardToStack>,
    mut commands: Commands,
) {
    let mut should_toggle = false;
    let mut should_dismiss = false;
    let mut should_dismiss_nav = false;
    let mut request = CommandBarOpenRequest::default();
    for intent in intents.read() {
        should_toggle |= intent.toggle;
        should_dismiss |= intent.dismiss;
        should_dismiss_nav |= intent.dismiss_nav;
        request.replace_active_stack |= intent.request.replace_active_stack;
        if intent.from_open {
            request.keep_open |= intent.request.keep_open
                || intent.request.query.is_some()
                || intent.request.picker.is_some();
        }
        if intent.request.query.is_some() {
            request.query.clone_from(&intent.request.query);
        }
        if intent.request.picker.is_some() {
            request.picker.clone_from(&intent.request.picker);
            request.picks.clone_from(&intent.request.picks);
            request
                .picker_label
                .clone_from(&intent.request.picker_label);
            request
                .picker_placeholder
                .clone_from(&intent.request.picker_placeholder);
            request.picker_typed = intent.request.picker_typed;
            request.picker_numbered = intent.request.picker_numbered;
        }
    }
    if !should_toggle && !should_dismiss && !should_dismiss_nav {
        return;
    }

    let Some((layout_e, is_open)) = layouts
        .iter()
        .find(|(_, _, host)| {
            host.is_some_and(|host| windows.get(host.0).is_ok_and(|window| window.focused))
        })
        .or_else(|| layouts.iter().next())
        .map(|(entity, open, _)| (entity, open))
    else {
        return;
    };
    let workspace = workspace.iter().next();
    let toggle_closes = should_toggle && is_open && !request.keep_open && request.picker.is_none();

    if (should_dismiss || toggle_closes) && is_open {
        commands.trigger(CommandBarPanelClose { layout: layout_e });
        if let Some(stack) = workspace.and_then(|snapshot| snapshot.stack) {
            restore_keyboard.write(RestoreKeyboardToStack { stack });
        }
        return;
    }

    if should_dismiss_nav && is_open {
        commands.trigger(CommandBarPanelClose { layout: layout_e });
        return;
    }

    if !should_toggle || toggle_closes {
        return;
    }

    let url = request.query.unwrap_or_else(|| {
        workspace
            .and_then(|snapshot| snapshot.stack)
            .and_then(|stack| {
                let Ok(stack_children) = children.get(stack) else {
                    return None;
                };
                stack_children
                    .iter()
                    .find_map(|entity| metadata.get(entity).ok())
            })
            .map(|page| page.url.clone())
            .unwrap_or_default()
    });
    commands.trigger(ProjectCommandBarOpen {
        layout: layout_e,
        url,
        tabs: workspace
            .map(|snapshot| snapshot.tabs.clone())
            .unwrap_or_default(),
        replace_active_stack: request.replace_active_stack,
        picker: request.picker,
        picks: request.picks,
        picker_label: request.picker_label,
        picker_placeholder: request.picker_placeholder,
        picker_typed: request.picker_typed,
        picker_numbered: request.picker_numbered,
    });
}

fn close_panel(trigger: On<CommandBarPanelClose>, mut commands: Commands) {
    commands.trigger(UiStateWrite::<CommandBarUiState>::from_event(
        trigger.event().layout,
        &CommandBarOpenEvent::default(),
    ));
}

fn dismiss_requested(
    mut bars: Query<
        (
            Entity,
            &mut Node,
            &mut Visibility,
            Has<WebviewNativeOverlay>,
        ),
        With<CommandBar>,
    >,
    panel_q: Query<Entity, (With<RendersLauncherPanel>, With<CommandBarPanelActive>)>,
    mut commands: Commands,
) {
    for layout_e in &panel_q {
        commands.trigger(CommandBarPanelClose { layout: layout_e });
    }
    if let Ok((modal_e, mut node, mut visibility, native_overlay)) = bars.single_mut()
        && node.display != Display::None
    {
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
}

fn reveal(
    mut commands: Commands,
    clock: Option<Res<Clock>>,
    mut bars: Populated<
        (
            Entity,
            &mut Visibility,
            &mut PendingCommandBarReveal,
            Option<&CommandBarRenderedOpen>,
            Option<&CommandBarNativeSize>,
            Has<WebviewWindowed>,
            Has<WebviewNativeOverlay>,
        ),
        With<CommandBar>,
    >,
) {
    let now = clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, mut vis, mut pending, rendered, native_size, native_windowed, native_overlay) in
        &mut bars
    {
        let rendered_open_id = rendered.map(|rendered| rendered.0);
        let has_native_size = native_size.is_some();
        let waiting_native = (native_windowed || native_overlay)
            && pending.open_id.is_open()
            && (rendered_open_id != Some(pending.open_id) || (native_windowed && !has_native_size));
        let elapsed = pending
            .started_at
            .map(|started_at| now.duration_since(started_at))
            .unwrap_or_default();
        if waiting_native && elapsed >= NATIVE_REVEAL_TIMEOUT {
            commands.entity(entity).remove::<PendingCommandBarReveal>();
            commands.trigger(vmux_ecs::UiEvent::<DismissRequest> {
                page: entity,
                payload: DismissRequest,
            });
            continue;
        }
        let next = if waiting_native {
            Some(pending.frames.saturating_add(1))
        } else if !pending.open_id.is_open() {
            Some(pending.frames)
        } else if rendered_open_id != Some(pending.open_id) {
            (pending.frames < REVEAL_FALLBACK_FRAMES).then_some(pending.frames + 1)
        } else {
            (pending.frames < REVEAL_FRAMES).then_some(pending.frames + 1)
        };
        match next {
            Some(frames) => pending.frames = frames,
            None => {
                *vis = Visibility::Visible;
                commands.entity(entity).remove::<PendingCommandBarReveal>();
            }
        }
    }
}

fn dismiss(
    trigger: On<vmux_ecs::UiEvent<DismissRequest>>,
    panels: Query<(), With<RendersLauncherPanel>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    if panels.contains(webview) {
        commands.trigger(CommandBarPanelClose { layout: webview });
    }
    commands.trigger(CommandBarDismiss::new(webview, true));
}
