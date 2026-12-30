use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::command_bar::{
    CommandPaletteAgentMenuToggleRequest, CommandPaletteBranchMenuToggleRequest,
    CommandPaletteModelMenuToggleRequest, CommandPalettePermissionMenuToggleRequest,
    CommandPaletteProjectMenuToggleRequest,
};

use super::{
    AgentMenuOpen, BranchMenuOpen, ModelMenuOpen, PaletteMenuCursor, PaletteOpen, PaletteSnapshot,
    PermissionMenuOpen, ProjectMenuOpen,
};

pub(super) struct TriggersPlugin;

impl Plugin for TriggersPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(vmux_ecs::UiIpcEventPlugin::<(
            CommandPaletteAgentMenuToggleRequest,
            CommandPaletteModelMenuToggleRequest,
            CommandPalettePermissionMenuToggleRequest,
            CommandPaletteProjectMenuToggleRequest,
            CommandPaletteBranchMenuToggleRequest,
        )>::default())
            .add_observer(toggle_agent)
            .add_observer(toggle_model)
            .add_observer(toggle_permission)
            .add_observer(toggle_project)
            .add_observer(toggle_branch);
    }
}

fn toggle_agent(
    trigger: On<vmux_ecs::UiEvent<CommandPaletteAgentMenuToggleRequest>>,
    palettes: Query<(&PaletteOpen, &PaletteSnapshot, Has<AgentMenuOpen>)>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let Ok((opened, snapshot, active)) = palettes.get(target) else {
        return;
    };
    if trigger.event().payload.open_id != opened.0.open_id {
        return;
    }
    let mut entity = commands.entity(target);
    entity.remove::<(
        AgentMenuOpen,
        ModelMenuOpen,
        PermissionMenuOpen,
        ProjectMenuOpen,
        BranchMenuOpen,
        PaletteMenuCursor,
    )>();
    if !active {
        let composer = &snapshot.projection.composer;
        let cursor = composer
            .agents
            .iter()
            .position(|agent| agent.url == composer.agent_url)
            .unwrap_or(0);
        entity.insert((AgentMenuOpen, PaletteMenuCursor(cursor)));
    }
}

fn toggle_model(
    trigger: On<vmux_ecs::UiEvent<CommandPaletteModelMenuToggleRequest>>,
    palettes: Query<(&PaletteOpen, &PaletteSnapshot, Has<ModelMenuOpen>)>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let Ok((opened, snapshot, active)) = palettes.get(target) else {
        return;
    };
    if trigger.event().payload.open_id != opened.0.open_id {
        return;
    }
    let mut entity = commands.entity(target);
    entity.remove::<(
        AgentMenuOpen,
        ModelMenuOpen,
        PermissionMenuOpen,
        ProjectMenuOpen,
        BranchMenuOpen,
        PaletteMenuCursor,
    )>();
    if !active {
        let composer = &snapshot.projection.composer;
        let cursor = composer
            .model_options
            .iter()
            .position(|model| model.id == composer.model_current_id)
            .unwrap_or(0);
        entity.insert((ModelMenuOpen, PaletteMenuCursor(cursor)));
    }
}

fn toggle_permission(
    trigger: On<vmux_ecs::UiEvent<CommandPalettePermissionMenuToggleRequest>>,
    palettes: Query<(&PaletteOpen, &PaletteSnapshot, Has<PermissionMenuOpen>)>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let Ok((opened, snapshot, active)) = palettes.get(target) else {
        return;
    };
    if trigger.event().payload.open_id != opened.0.open_id {
        return;
    }
    let mut entity = commands.entity(target);
    entity.remove::<(
        AgentMenuOpen,
        ModelMenuOpen,
        PermissionMenuOpen,
        ProjectMenuOpen,
        BranchMenuOpen,
        PaletteMenuCursor,
    )>();
    if !active {
        let composer = &snapshot.projection.composer;
        let cursor = composer
            .permission_modes
            .iter()
            .position(|mode| mode.id == composer.permission_current_id)
            .unwrap_or(0);
        entity.insert((PermissionMenuOpen, PaletteMenuCursor(cursor)));
    }
}

fn toggle_project(
    trigger: On<vmux_ecs::UiEvent<CommandPaletteProjectMenuToggleRequest>>,
    palettes: Query<(&PaletteOpen, &PaletteSnapshot, Has<ProjectMenuOpen>)>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let Ok((opened, snapshot, active)) = palettes.get(target) else {
        return;
    };
    if trigger.event().payload.open_id != opened.0.open_id {
        return;
    }
    let mut entity = commands.entity(target);
    entity.remove::<(
        AgentMenuOpen,
        ModelMenuOpen,
        PermissionMenuOpen,
        ProjectMenuOpen,
        BranchMenuOpen,
        PaletteMenuCursor,
    )>();
    if !active {
        let cursor = snapshot
            .projection
            .composer
            .projects
            .iter()
            .filter(|project| project.depth == 0)
            .position(|project| project.is_active)
            .unwrap_or(0);
        entity.insert((ProjectMenuOpen, PaletteMenuCursor(cursor)));
    }
}

fn toggle_branch(
    trigger: On<vmux_ecs::UiEvent<CommandPaletteBranchMenuToggleRequest>>,
    palettes: Query<(&PaletteOpen, &PaletteSnapshot, Has<BranchMenuOpen>)>,
    mut commands: Commands,
) {
    let target = trigger.event().page;
    let Ok((opened, snapshot, active)) = palettes.get(target) else {
        return;
    };
    if trigger.event().payload.open_id != opened.0.open_id {
        return;
    }
    let mut entity = commands.entity(target);
    entity.remove::<(
        AgentMenuOpen,
        ModelMenuOpen,
        PermissionMenuOpen,
        ProjectMenuOpen,
        BranchMenuOpen,
        PaletteMenuCursor,
    )>();
    if !active {
        let composer = &snapshot.projection.composer;
        let cursor = snapshot
            .branches
            .iter()
            .position(|branch| branch.branch == composer.branch_label)
            .unwrap_or(0);
        entity.insert((BranchMenuOpen, PaletteMenuCursor(cursor)));
    }
}
