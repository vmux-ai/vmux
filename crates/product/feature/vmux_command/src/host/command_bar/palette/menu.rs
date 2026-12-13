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

type MenuCursorQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static PaletteOpen,
        &'static PaletteSnapshot,
        &'static mut PaletteMenuCursor,
        Has<AgentMenuOpen>,
        Has<ModelMenuOpen>,
        Has<PermissionMenuOpen>,
        Has<ProjectMenuOpen>,
        Has<BranchMenuOpen>,
    ),
>;

type MenuActivationQuery<'w, 's> = Query<
    'w,
    's,
    (
        &'static PaletteOpen,
        &'static mut PaletteDraftInput,
        &'static PaletteSnapshot,
        Has<AgentMenuOpen>,
        Has<ModelMenuOpen>,
        Has<PermissionMenuOpen>,
        Has<ProjectMenuOpen>,
        Has<BranchMenuOpen>,
    ),
>;
