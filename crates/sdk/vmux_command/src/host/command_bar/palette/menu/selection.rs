use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{
    CommandPaletteMenuActivateRequest, CommandPaletteMenuDismissRequest,
    CommandPaletteMenuHighlightRequest, CommandPaletteMenuMoveRequest, StartGoToBranch,
    StartSelectMode, StartSelectModel, StartSelectWorkspace,
};
use vmux_ecs::UiEvent;

use super::{
    AgentMenuOpen, BranchMenuOpen, ModelMenuOpen, PaletteDraftInput, PaletteMenuCursor,
    PaletteOpen, PaletteSnapshot, PermissionMenuOpen, ProjectMenuOpen,
};
use crate::{CommandBindingPlugin, CommandDispatch};

pub(super) struct SelectionPlugin;

impl Plugin for SelectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_ecs::UiIpcEventPlugin::<(
                CommandPaletteMenuMoveRequest,
                CommandPaletteMenuHighlightRequest,
                CommandPaletteMenuActivateRequest,
                CommandPaletteMenuDismissRequest,
            )>::default(),
            CommandBindingPlugin {
                registrations: &[
                    CommandBarMenuNextBinding::COMMAND_BINDING,
                    CommandBarMenuPreviousBinding::COMMAND_BINDING,
                    CommandBarMenuChooseBinding::COMMAND_BINDING,
                    CommandBarMenuDismissBinding::COMMAND_BINDING,
                ],
            },
        ))
        .add_observer(navigate)
        .add_observer(highlight)
        .add_observer(activate)
        .add_observer(dismiss_input)
        .add_observer(move_cursor)
        .add_observer(choose)
        .add_observer(dismiss);
    }
}

#[crate::command]
struct CommandBarMenuNextBinding;

#[crate::command]
struct CommandBarMenuPreviousBinding;

#[crate::command]
struct CommandBarMenuChooseBinding;

#[crate::command]
struct CommandBarMenuDismissBinding;

fn navigate(
    trigger: On<UiEvent<CommandPaletteMenuMoveRequest>>,
    mut palettes: Query<(
        &PaletteOpen,
        &PaletteSnapshot,
        &mut PaletteMenuCursor,
        Has<AgentMenuOpen>,
        Has<ModelMenuOpen>,
        Has<PermissionMenuOpen>,
        Has<ProjectMenuOpen>,
        Has<BranchMenuOpen>,
    )>,
) {
    let Ok((opened, snapshot, mut cursor, agent, model, permission, project, branch)) =
        palettes.get_mut(trigger.event().page)
    else {
        return;
    };
    let request = &trigger.event().payload;
    if request.open_id != opened.0.open_id {
        return;
    }
    let composer = &snapshot.projection.composer;
    let rows = if agent {
        composer.agents.len()
    } else if model {
        composer.model_options.len()
    } else if permission {
        composer.permission_modes.len()
    } else if project {
        composer
            .projects
            .iter()
            .filter(|project| project.depth == 0)
            .count()
            + 1
    } else if branch {
        snapshot.branches.len()
    } else {
        return;
    };
    if rows == 0 {
        return;
    }
    let current = cursor.0.min(rows - 1);
    if agent && composer.offline_only {
        let next_local = if request.next {
            ((current + 1)..rows).find(|&idx| composer.agents[idx].is_local)
        } else {
            (0..current)
                .rev()
                .find(|&idx| composer.agents[idx].is_local)
        };
        if let Some(idx) = next_local {
            cursor.0 = idx;
        } else if !composer.agents[current].is_local
            && let Some(idx) = composer.agents.iter().position(|item| item.is_local)
        {
            cursor.0 = idx;
        }
        return;
    }
    cursor.0 = if request.next {
        (current + 1).min(rows - 1)
    } else {
        current.saturating_sub(1)
    };
}

fn highlight(
    trigger: On<UiEvent<CommandPaletteMenuHighlightRequest>>,
    mut palettes: Query<(
        &PaletteOpen,
        &PaletteSnapshot,
        &mut PaletteMenuCursor,
        Has<AgentMenuOpen>,
        Has<ModelMenuOpen>,
        Has<PermissionMenuOpen>,
        Has<ProjectMenuOpen>,
        Has<BranchMenuOpen>,
    )>,
) {
    let Ok((opened, snapshot, mut cursor, agent, model, permission, project, branch)) =
        palettes.get_mut(trigger.event().page)
    else {
        return;
    };
    let request = &trigger.event().payload;
    if request.open_id != opened.0.open_id {
        return;
    }
    let composer = &snapshot.projection.composer;
    let rows = if agent {
        composer.agents.len()
    } else if model {
        composer.model_options.len()
    } else if permission {
        composer.permission_modes.len()
    } else if project {
        composer
            .projects
            .iter()
            .filter(|project| project.depth == 0)
            .count()
            + 1
    } else if branch {
        snapshot.branches.len()
    } else {
        return;
    };
    let index = request.index as usize;
    if index < rows && (!agent || !composer.offline_only || composer.agents[index].is_local) {
        cursor.0 = index;
    }
}

fn activate(
    trigger: On<UiEvent<CommandPaletteMenuActivateRequest>>,
    mut palettes: Query<(
        &PaletteOpen,
        &mut PaletteDraftInput,
        &PaletteSnapshot,
        Has<AgentMenuOpen>,
        Has<ModelMenuOpen>,
        Has<PermissionMenuOpen>,
        Has<ProjectMenuOpen>,
        Has<BranchMenuOpen>,
    )>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let Ok((opened, mut input, snapshot, agent, model, permission, project, branch)) =
        palettes.get_mut(target)
    else {
        return;
    };
    let request = &trigger.event().payload;
    if request.open_id != opened.0.open_id {
        return;
    }
    let index = request.index as usize;
    let composer = &snapshot.projection.composer;
    if agent {
        let Some(selected) = composer.agents.get(index) else {
            return;
        };
        if composer.offline_only && !selected.is_local {
            return;
        }
        input.target_url.clone_from(&selected.url);
        input.selected = 0;
        input.navigating = false;
        input.history_cursor = None;
        input.history_scratch.clear();
        input.set_changed();
    } else if model {
        let Some(selected) = composer.model_options.get(index) else {
            return;
        };
        commands.trigger(UiEvent {
            page: target,
            payload: StartSelectModel {
                agent_key: composer.model_agent_key.clone(),
                model_id: selected.id.clone(),
            },
        });
    } else if permission {
        let Some(selected) = composer.permission_modes.get(index) else {
            return;
        };
        commands.trigger(UiEvent {
            page: target,
            payload: StartSelectMode {
                agent_key: composer.permission_agent_key.clone(),
                mode_id: selected.id.clone(),
            },
        });
    } else if project {
        let projects: Vec<_> = composer
            .projects
            .iter()
            .filter(|row| row.depth == 0)
            .collect();
        if index == projects.len() {
            commands.trigger(UiEvent {
                page: target,
                payload: StartSelectWorkspace {
                    current_dir: composer.cwd.clone(),
                },
            });
        } else {
            let Some(selected) = projects.get(index) else {
                return;
            };
            commands.trigger(UiEvent {
                page: target,
                payload: StartGoToBranch {
                    project: selected.path.clone(),
                    branch: String::new(),
                    checkout: String::new(),
                },
            });
        }
    } else if branch {
        let Some(selected) = snapshot.branches.get(index) else {
            return;
        };
        commands.trigger(UiEvent {
            page: target,
            payload: StartGoToBranch {
                project: composer.project.clone(),
                branch: selected.branch.clone(),
                checkout: selected.checkout.clone(),
            },
        });
    } else {
        return;
    }
    commands.entity(target).remove::<(
        AgentMenuOpen,
        ModelMenuOpen,
        PermissionMenuOpen,
        ProjectMenuOpen,
        BranchMenuOpen,
        PaletteMenuCursor,
    )>();
}

fn dismiss_input(
    trigger: On<UiEvent<CommandPaletteMenuDismissRequest>>,
    palettes: Query<&PaletteOpen>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let Ok(opened) = palettes.get(target) else {
        return;
    };
    if trigger.event().payload.open_id != opened.0.open_id {
        return;
    }
    commands.entity(target).remove::<(
        AgentMenuOpen,
        ModelMenuOpen,
        PermissionMenuOpen,
        ProjectMenuOpen,
        BranchMenuOpen,
        PaletteMenuCursor,
    )>();
}

fn move_cursor(
    trigger: On<CommandDispatch>,
    next: Query<(), With<CommandBarMenuNextBinding>>,
    previous: Query<(), With<CommandBarMenuPreviousBinding>>,
    palettes: Query<&PaletteOpen>,
    mut commands: Commands,
) {
    let command = trigger.event().command;
    let next = if next.contains(command) {
        true
    } else if previous.contains(command) {
        false
    } else {
        return;
    };
    let target = trigger.event().invocation.caller;
    let Ok(opened) = palettes.get(target) else {
        return;
    };
    commands.trigger(UiEvent {
        page: target,
        payload: CommandPaletteMenuMoveRequest {
            open_id: opened.0.open_id,
            next,
        },
    });
}

fn choose(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<CommandBarMenuChooseBinding>>,
    palettes: Query<(&PaletteOpen, &PaletteMenuCursor)>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event().command) {
        return;
    }
    let target = trigger.event().invocation.caller;
    let Ok((opened, menu)) = palettes.get(target) else {
        return;
    };
    commands.trigger(UiEvent {
        page: target,
        payload: CommandPaletteMenuActivateRequest {
            open_id: opened.0.open_id,
            index: menu.0 as u32,
        },
    });
}

fn dismiss(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<CommandBarMenuDismissBinding>>,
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
    commands.trigger(UiEvent {
        page: target,
        payload: CommandPaletteMenuDismissRequest {
            open_id: opened.0.open_id,
        },
    });
}
