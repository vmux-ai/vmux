use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{PaletteDraftInput, PaletteOpen, PaletteSnapshot};

mod selection;
mod triggers;

pub(super) struct MenuPlugin;

impl Plugin for MenuPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((triggers::TriggersPlugin, selection::SelectionPlugin));
    }
}

#[derive(Component)]
pub(super) struct AgentMenuOpen;

#[derive(Component)]
pub(super) struct ModelMenuOpen;

#[derive(Component)]
pub(super) struct PermissionMenuOpen;

#[derive(Component)]
pub(super) struct ProjectMenuOpen;

#[derive(Component)]
pub(super) struct BranchMenuOpen;

#[derive(Component, Default)]
pub(super) struct PaletteMenuCursor(pub(super) usize);
