use crate::CommandBar;
use crate::host::command_bar::CommandBarDismiss;
use crate::host::command_bar::panel::CommandBarPanelActive;
use crate::host::snapshot::CommandBarWorkspaceSnapshot;
use crate::{CommandBarOpenProjection, ReadCommandRequests};
use bevy_app::prelude::*;
use bevy_cef::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use std::time::{Duration, Instant};
use vmux_api::command_bar::{
    CommandBarOpenEvent, CommandBarReadyEvent, CommandBarRenderedEvent, CommandBarSizeEvent,
    DeactivateRequest, DismissRequest, OpenId,
};
use vmux_api::open_target::OpenTarget;
use vmux_ecs::launcher::{LauncherDismissRequest, RendersLauncherPanel, RestoreKeyboardToStack};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{CommandSet, DomainSet, KeyboardOwner, PipelinePlugin};
use vmux_flex::prelude::*;

pub use requests::CommandBarOpenRequest;
use requests::{
    CommandBarCommandsRequest, CommandBarDismissOnCloseRequest, CommandBarDismissOnNavigateRequest,
    CommandBarEditPageRequest, CommandBarPathRequest, CommandBarToggleRequest, OpenRequests,
    OpenSources,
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
            ))
            .add_message::<CommandBarEditPageRequest>()
            .add_message::<CommandBarPathRequest>()
            .add_message::<CommandBarCommandsRequest>()
            .add_message::<CommandBarDismissOnCloseRequest>()
            .add_message::<CommandBarDismissOnNavigateRequest>()
            .add_message::<CommandBarOpenRequest>()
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
            .add_message::<vmux_ecs::ContributedCommandChosen>()
            .add_message::<RestoreKeyboardToStack>()
            .add_plugins(vmux_ecs::UiIpcEventPlugin::<(
                DismissRequest,
                DeactivateRequest,
                CommandBarReadyEvent,
                CommandBarRenderedEvent,
                CommandBarSizeEvent,
            )>::default())
            .add_plugins(surface::SurfacePlugin)
            .add_observer(dismiss)
            .add_observer(close_panel)
            .add_systems(
                Update,
                prewarm
                    .in_set(ControllerSet::Prewarm)
                    .before(CefSystems::CreateAndResize)
                    .run_if(any_with_component::<CommandBar>),
            )
            .add_systems(
                Update,
                open.in_set(ApplyCommandBarRequests)
                    .in_set(ControllerSet::Open)
                    .after(ControllerSet::Prewarm)
                    .after(vmux_ecs::workspace::TabCommandSet)
                    .after(vmux_ecs::workspace::StackCommandSet),
            )
            .add_systems(
                Update,
                dismiss_requested
                    .after(CommandSet::ReadRequests)
                    .before(vmux_ecs::workspace::ComputeFocusSet)
                    .run_if(on_message::<LauncherDismissRequest>),
            )
            .add_systems(
                PostUpdate,
                reveal
                    .chain()
                    .after(LayoutSystems::Layout)
                    .run_if(any_with_component::<PendingCommandBarReveal>),
            )
            .add_systems(
                Update,
                schedule_reveal_tick
                    .after(CommandSet::ReadRequests)
                    .run_if(any_with_component::<PendingCommandBarReveal>),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ControllerSet {
    Prewarm,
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

#[derive(Component, Clone, Copy, Debug, Default)]
pub struct CommandBarNativeSize {
    pub width: f32,
    pub height: f32,
    pub shell_left: f32,
    pub shell_top: f32,
    pub shell_width: f32,
    pub shell_height: f32,
}

#[derive(Component)]
pub struct PendingCommandBarReveal {
    frames: u8,
    open_id: OpenId,
    payload: Option<CommandBarOpenEvent>,
    started_at: Option<Instant>,
    last_retry: Option<Instant>,
}

#[derive(SystemParam)]
pub(super) struct CommandBarReveal<'w, 's> {
    clock: Option<Res<'w, Clock>>,
    bars: RevealBars<'w, 's>,
}

impl CommandBarReveal<'_, '_> {
    const REVEAL_FRAMES: u8 = 2;
    const REVEAL_FALLBACK_FRAMES: u8 = 10;
    const NATIVE_REVEAL_TIMEOUT: Duration = Duration::from_secs(2);
    pub(super) const OPEN_RETRY_INTERVAL: Duration = Duration::from_millis(100);

    pub(super) fn is_active(reveal: &PendingCommandBarReveal) -> bool {
        reveal.open_id.is_open()
    }

    fn next_frame(
        reveal: &PendingCommandBarReveal,
        rendered_open_id: Option<OpenId>,
        native_windowed: bool,
        native_overlay: bool,
        has_native_size: bool,
    ) -> Option<u8> {
        if (native_windowed || native_overlay)
            && reveal.open_id.is_open()
            && (rendered_open_id != Some(reveal.open_id) || (native_windowed && !has_native_size))
        {
            return Some(reveal.frames.saturating_add(1));
        }
        if !reveal.open_id.is_open() {
            return Some(reveal.frames);
        }
        if rendered_open_id != Some(reveal.open_id) {
            if reveal.frames >= Self::REVEAL_FALLBACK_FRAMES {
                return None;
            }
            return Some(reveal.frames + 1);
        }
        if reveal.frames >= Self::REVEAL_FRAMES {
            None
        } else {
            Some(reveal.frames + 1)
        }
    }

    fn timed_out(
        reveal: &PendingCommandBarReveal,
        now: Instant,
        rendered_open_id: Option<OpenId>,
        native_windowed: bool,
        native_overlay: bool,
        has_native_size: bool,
    ) -> bool {
        let elapsed = reveal
            .started_at
            .map(|started_at| now.duration_since(started_at))
            .unwrap_or_default();
        (native_windowed || native_overlay)
            && reveal.open_id.is_open()
            && elapsed >= Self::NATIVE_REVEAL_TIMEOUT
            && (rendered_open_id != Some(reveal.open_id) || (native_windowed && !has_native_size))
    }

    pub(super) fn should_retry(
        reveal: &PendingCommandBarReveal,
        rendered_open_id: Option<OpenId>,
    ) -> bool {
        reveal.open_id.is_open()
            && reveal.payload.is_some()
            && rendered_open_id != Some(reveal.open_id)
    }

    pub(super) fn accepts_size(reveal: &PendingCommandBarReveal) -> bool {
        reveal.open_id.is_open() && reveal.payload.is_some()
    }
}

#[derive(EntityEvent)]
struct CommandBarPanelClose {
    #[event_target]
    layout: Entity,
}

type PrewarmBars<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Node,
        &'static mut Visibility,
        Has<KeyboardOwner>,
        Has<PendingCommandBarReveal>,
        Has<WebviewNativeOverlay>,
    ),
    With<CommandBar>,
>;

type RevealBars<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Visibility,
        &'static mut PendingCommandBarReveal,
        Option<&'static CommandBarRenderedOpen>,
        Option<&'static CommandBarNativeSize>,
        Has<WebviewWindowed>,
        Has<WebviewNativeOverlay>,
    ),
    With<CommandBar>,
>;

type CloseBars<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static mut Node,
        &'static mut Visibility,
        Has<WebviewNativeOverlay>,
    ),
    With<CommandBar>,
>;

#[derive(SystemParam)]
struct CommandBarSurface<'w, 's> {
    bars: CloseBars<'w, 's>,
}

impl CommandBarSurface<'_, '_> {
    fn close(&mut self) -> Option<Entity> {
        let Ok((entity, mut node, mut visibility, native_overlay)) = self.bars.single_mut() else {
            return None;
        };
        if native_overlay {
            node.display = Display::Flex;
            *visibility = Visibility::Visible;
        } else {
            node.display = Display::None;
            *visibility = Visibility::Hidden;
        }
        Some(entity)
    }

    fn close_visible(&mut self) -> Option<Entity> {
        let Ok((entity, mut node, mut visibility, native_overlay)) = self.bars.single_mut() else {
            return None;
        };
        if node.display == Display::None {
            return None;
        }
        if native_overlay {
            node.display = Display::Flex;
            *visibility = Visibility::Visible;
        } else {
            node.display = Display::None;
            *visibility = Visibility::Hidden;
        }
        Some(entity)
    }
}

fn schedule_reveal_tick(
    pending: Query<(
        Entity,
        &PendingCommandBarReveal,
        Has<Deadline<CommandBarRevealTick>>,
    )>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for (entity, reveal, has_deadline) in &pending {
        if CommandBarReveal::is_active(reveal) {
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

fn prewarm(mut commands: Commands, mut modal_q: PrewarmBars) {
    let Ok((
        modal_e,
        mut modal_node,
        mut modal_vis,
        has_keyboard_target,
        pending_reveal,
        native_overlay,
    )) = modal_q.single_mut()
    else {
        return;
    };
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
    mut open_requests: OpenRequests,
    sources: OpenSources,
    mut restore_keyboard: MessageWriter<RestoreKeyboardToStack>,
    mut commands: Commands,
) {
    let (should_toggle, should_dismiss, should_dismiss_nav, request) = open_requests.read();
    if !should_toggle && !should_dismiss && !should_dismiss_nav {
        return;
    }

    let Some((layout_e, is_open)) = sources.layout() else {
        return;
    };
    let focus: &CommandBarWorkspaceSnapshot = &sources.workspace;
    let context = (*sources.context).clone();
    let locale = sources.locale();
    let toggle_closes = should_toggle && is_open && !request.keep_open && request.picker.is_none();
    let replace_active_stack = request.replace_active_stack;
    let url_override = request.query;
    let picker = request.picker;
    let picks = request.picks;
    let picker_label = request.picker_label;
    let picker_placeholder = request.picker_placeholder;
    let picker_typed = request.picker_typed;
    let picker_numbered = request.picker_numbered;

    if (should_dismiss || toggle_closes) && is_open {
        commands.trigger(CommandBarPanelClose { layout: layout_e });
        if let Some(stack) = focus.stack {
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

    let current_url = sources.current_url(url_override);
    let bar_tabs = focus.tabs.clone();
    let target = replace_active_stack.then_some(OpenTarget::InPlace);
    static NEXT_OPEN_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let next_id = NEXT_OPEN_ID
        .fetch_add(1, std::sync::atomic::Ordering::Relaxed)
        .max(1);
    let mut payload = sources.projector.project(CommandBarOpenProjection {
        open_id: OpenId(next_id),
        native_windowed: false,
        context,
        url: current_url,
        pages: (*sources.pages).clone(),
        projects: (*sources.projects).clone(),
        work: (*sources.work).clone(),
        locale: locale.clone(),
        tabs: bar_tabs,
        target,
    });
    payload.picker = picker;
    payload.picker_label = picker_label;
    payload.picker_placeholder = picker_placeholder;
    payload.picker_typed = picker_typed;
    payload.picker_numbered = picker_numbered;
    payload.caret_at_end =
        super::palette::PaletteQuery(&payload.url).opens_at_end(payload.picker.as_ref());
    payload.picks = picks;
    commands.trigger(vmux_ecs::UiStateWrite::<
        vmux_api::command_bar::CommandBarUiState,
    >::from_event(layout_e, &payload));
}

fn close_panel(trigger: On<CommandBarPanelClose>, mut commands: Commands) {
    commands.trigger(vmux_ecs::UiStateWrite::<
        vmux_api::command_bar::CommandBarUiState,
    >::from_event(
        trigger.event().layout, &CommandBarOpenEvent::default()
    ));
}

fn dismiss_requested(
    mut surface: CommandBarSurface,
    panel_q: Query<Entity, (With<RendersLauncherPanel>, With<CommandBarPanelActive>)>,
    mut commands: Commands,
) {
    for layout_e in &panel_q {
        commands.trigger(CommandBarPanelClose { layout: layout_e });
    }
    if let Some(modal_e) = surface.close_visible() {
        commands
            .entity(modal_e)
            .remove::<KeyboardOwner>()
            .remove::<CommandBarRenderedOpen>()
            .remove::<PendingCommandBarReveal>()
            .remove::<CommandBarRecreating>();
    }
}

fn reveal(mut commands: Commands, mut state: CommandBarReveal) {
    let now = state
        .clock
        .as_deref()
        .map_or_else(Instant::now, |clock| clock.now());
    for (entity, mut vis, mut pending, rendered, native_size, native_windowed, native_overlay) in
        &mut state.bars
    {
        let rendered_open_id = rendered.map(|rendered| rendered.0);
        if CommandBarReveal::timed_out(
            &pending,
            now,
            rendered_open_id,
            native_windowed,
            native_overlay,
            native_size.is_some(),
        ) {
            commands.entity(entity).remove::<PendingCommandBarReveal>();
            commands.trigger(vmux_ecs::UiEvent::<DismissRequest> {
                page: entity,
                payload: DismissRequest,
            });
            continue;
        }
        match CommandBarReveal::next_frame(
            &pending,
            rendered_open_id,
            native_windowed,
            native_overlay,
            native_size.is_some(),
        ) {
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
