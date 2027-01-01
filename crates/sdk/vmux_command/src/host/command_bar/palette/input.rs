use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{
    CommandBarOpenEvent, CommandBarUiState, CommandBarUiStatePatch, CommandPaletteDraftRequest,
    CommandPaletteHighlightRequest, CommandPaletteHistoryMoveRequest, CommandPaletteSubmitRequest,
};
use vmux_ecs::UiStateWrite;
use vmux_manifest::command::HostsLauncher;

use super::menu::{
    AgentMenuOpen, BranchMenuOpen, ModelMenuOpen, PaletteMenuCursor, PermissionMenuOpen,
    ProjectMenuOpen,
};
use super::{PaletteDraftInput, PaletteOpen, PaletteSnapshot};
use crate::host::command_bar::CommandBarDismiss;
use crate::{CommandBindingPlugin, CommandDispatch, CommandPaletteSurface};

pub(super) struct PaletteInputPlugin;

impl Plugin for PaletteInputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_ecs::UiIpcEventPlugin::<(
                CommandPaletteDraftRequest,
                CommandPaletteHighlightRequest,
                CommandPaletteHistoryMoveRequest,
            )>::default(),
            CommandBindingPlugin {
                registrations: &[
                    CommandBarNextBinding::COMMAND_BINDING,
                    CommandBarPreviousBinding::COMMAND_BINDING,
                    CommandBarCompleteBinding::COMMAND_BINDING,
                    CommandBarDismissBinding::COMMAND_BINDING,
                    CommandBarSubmitBinding::COMMAND_BINDING,
                ],
            },
        ))
        .add_observer(open)
        .add_observer(update)
        .add_observer(highlight)
        .add_observer(history)
        .add_observer(next)
        .add_observer(previous)
        .add_observer(complete)
        .add_observer(dismiss)
        .add_observer(submit);
    }
}

#[crate::command]
struct CommandBarNextBinding;

#[crate::command]
struct CommandBarPreviousBinding;

#[crate::command]
struct CommandBarCompleteBinding;

#[crate::command]
struct CommandBarDismissBinding;

#[crate::command]
struct CommandBarSubmitBinding;

fn open(
    trigger: On<UiStateWrite<CommandBarUiState>>,
    mut palettes: Query<(
        &mut PaletteOpen,
        &mut PaletteDraftInput,
        &mut PaletteSnapshot,
        Has<HostsLauncher>,
    )>,
    mut commands: Commands,
) {
    let Some(opened) =
        <CommandBarUiStatePatch as vmux_api::UiStatePatch<CommandBarOpenEvent>>::payload(
            &trigger.event().update,
        )
    else {
        return;
    };
    let webview = trigger.event().webview;
    let Ok((mut current, mut draft, mut snapshot, start)) = palettes.get_mut(webview) else {
        return;
    };
    current.0.clone_from(opened);
    if draft.initialized && draft.open_id == opened.open_id {
        commands.trigger(vmux_ecs::UiEvent {
            page: webview,
            payload: CommandPaletteDraftRequest {
                open_id: opened.open_id,
                query: draft.query.clone(),
                start,
            },
        });
        return;
    }
    draft.initialized = true;
    draft.open_id = opened.open_id;
    draft.query.clone_from(&opened.url);
    draft.result_query.clone_from(&opened.url);
    draft.result_pending = None;
    draft.result_due = None;
    draft.target_url.clear();
    draft.selected = 0;
    draft.navigating = false;
    draft.history_cursor = None;
    draft.history_scratch.clear();
    commands.entity(webview).remove::<(
        AgentMenuOpen,
        ModelMenuOpen,
        PermissionMenuOpen,
        ProjectMenuOpen,
        BranchMenuOpen,
        PaletteMenuCursor,
    )>();
    draft.input_revision = draft.input_revision.wrapping_add(1).max(1);
    draft.close_revision = 0;
    snapshot.open_id = opened.open_id;
    snapshot.projection = Default::default();
    commands.trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: CommandPaletteDraftRequest {
            open_id: opened.open_id,
            query: opened.url.clone(),
            start,
        },
    });
}

fn update(
    trigger: On<vmux_ecs::UiEvent<CommandPaletteDraftRequest>>,
    mut palettes: Query<(&PaletteOpen, &mut PaletteDraftInput)>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let Ok((opened, mut draft)) = palettes.get_mut(target) else {
        return;
    };
    let request = &trigger.event().payload;
    if request.open_id != opened.0.open_id {
        return;
    }
    draft.open_id = request.open_id;
    if draft.query != request.query {
        draft.history_cursor = None;
        draft.history_scratch.clear();
        draft.query.clone_from(&request.query);
        draft.selected = 0;
        draft.navigating = false;
        commands.entity(target).remove::<(
            AgentMenuOpen,
            ModelMenuOpen,
            PermissionMenuOpen,
            ProjectMenuOpen,
            BranchMenuOpen,
            PaletteMenuCursor,
        )>();
    }
    draft.surface = if request.start {
        CommandPaletteSurface::Start
    } else {
        CommandPaletteSurface::Modal
    };
}

fn highlight(
    trigger: On<vmux_ecs::UiEvent<CommandPaletteHighlightRequest>>,
    mut palettes: Query<(&PaletteOpen, &mut PaletteDraftInput, &PaletteSnapshot)>,
) {
    let target = trigger.event().page;
    let Ok((opened, mut input, snapshot)) = palettes.get_mut(target) else {
        return;
    };
    let request = &trigger.event().payload;
    if request.open_id != opened.0.open_id {
        return;
    }
    let rows = snapshot.projection.rows.len();
    input.selected = (request.index as usize).min(rows.saturating_sub(1));
    input.navigating = true;
}

fn history(
    trigger: On<vmux_ecs::UiEvent<CommandPaletteHistoryMoveRequest>>,
    mut palettes: Query<(&PaletteOpen, &mut PaletteDraftInput, &PaletteSnapshot)>,
) {
    let target = trigger.event().page;
    let Ok((opened, mut input, snapshot)) = palettes.get_mut(target) else {
        return;
    };
    let request = &trigger.event().payload;
    if request.open_id != opened.0.open_id {
        return;
    }
    let history = &snapshot.prompt_history;
    if history.is_empty() {
        return;
    }
    let clamped = input
        .history_cursor
        .map(|index| index.min(history.len() - 1));
    let current = input.query.clone();
    let (query, cursor, scratch) = if request.older {
        let next = clamped.map_or(history.len() - 1, |index| index.saturating_sub(1));
        let scratch = match clamped {
            Some(_) => input.history_scratch.clone(),
            None => current,
        };
        (history[next].clone(), Some(next), scratch)
    } else {
        match clamped {
            Some(index) if index + 1 < history.len() => (
                history[index + 1].clone(),
                Some(index + 1),
                input.history_scratch.clone(),
            ),
            Some(_) => (
                input.history_scratch.clone(),
                None,
                input.history_scratch.clone(),
            ),
            None => return,
        }
    };
    input.query = query;
    input.history_cursor = cursor;
    input.history_scratch = scratch;
    input.selected = 0;
    input.navigating = false;
    input.input_revision = input.input_revision.wrapping_add(1).max(1);
}

fn next(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<CommandBarNextBinding>>,
    mut palettes: Query<(&mut PaletteDraftInput, &PaletteSnapshot)>,
) {
    if !bindings.contains(trigger.event().command) {
        return;
    }
    let target = trigger.event().invocation.caller;
    let Ok((mut input, snapshot)) = palettes.get_mut(target) else {
        return;
    };
    let rows = snapshot.projection.rows.len();
    input.selected = (input.selected + 1).min(rows.saturating_sub(1));
    input.navigating = true;
    input.input_revision = input.input_revision.wrapping_add(1).max(1);
}

fn previous(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<CommandBarPreviousBinding>>,
    mut palettes: Query<&mut PaletteDraftInput>,
) {
    if !bindings.contains(trigger.event().command) {
        return;
    }
    let target = trigger.event().invocation.caller;
    let Ok(mut input) = palettes.get_mut(target) else {
        return;
    };
    input.selected = input.selected.saturating_sub(1);
    input.navigating = true;
    input.input_revision = input.input_revision.wrapping_add(1).max(1);
}

fn complete(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<CommandBarCompleteBinding>>,
    mut palettes: Query<(&mut PaletteDraftInput, &PaletteSnapshot)>,
) {
    if !bindings.contains(trigger.event().command) {
        return;
    }
    let target = trigger.event().invocation.caller;
    let Ok((mut input, snapshot)) = palettes.get_mut(target) else {
        return;
    };
    if snapshot.projection.ghost.is_empty() {
        return;
    }
    input.query.push_str(&snapshot.projection.ghost);
    input.selected = 0;
    input.navigating = false;
    input.input_revision = input.input_revision.wrapping_add(1).max(1);
}

fn dismiss(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<CommandBarDismissBinding>>,
    mut palettes: Query<&mut PaletteDraftInput>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event().command) {
        return;
    }
    let target = trigger.event().invocation.caller;
    let Ok(mut input) = palettes.get_mut(target) else {
        return;
    };
    input.close_revision = input.close_revision.wrapping_add(1).max(1);
    commands.trigger(CommandBarDismiss {
        webview: target,
        restore_keyboard: true,
    });
}

fn submit(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<CommandBarSubmitBinding>>,
    palettes: Query<&PaletteOpen>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event().command) {
        return;
    }
    let target = trigger.event().invocation.caller;
    let Ok(opened) = palettes.get(target) else {
        return;
    };
    commands.trigger(vmux_ecs::UiEvent {
        page: target,
        payload: CommandPaletteSubmitRequest {
            open_id: opened.0.open_id,
        },
    });
}
