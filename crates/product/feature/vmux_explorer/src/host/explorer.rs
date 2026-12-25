use std::path::PathBuf;

use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::UiIpcEventPlugin;
use vmux_ecs::event::{
    ExplorerCollapseAll, ExplorerFilesToggle, ExplorerOpenEditorsToggle, ExplorerOutlineToggle,
    ExplorerPanelSetVisible, ExplorerPanelViewSet, ExplorerPanelViewportWidth, ExplorerPanelWidth,
    ExplorerRevealCurrent, ExplorerTreePrefetch, ExplorerTreeRefresh, ExplorerTreeToggle,
    FileDirEntry,
};
pub(super) use vmux_ecs::event::{
    ExplorerDirectory as TreeDirectory, ExplorerDirectoryExpanded as TreeDirectoryExpanded,
};

use entry::ExplorerEntryPlugin;
use panel::PanelPlugin;
pub use panel::StackExplorerVisibility;
use search::SearchPlugin;
use tree::{ExplorerTreeDirRefresh, ExplorerTreeLookup, ExplorerTreeSubtreeEvict, TreePlugin};

mod entry;
mod fs;
mod panel;
mod search;
mod tree;

#[cfg(test)]
mod tests;

pub(super) const EXPLORER_TREE_IDLE_CAPACITY: usize = 4;
pub(super) const EXPLORER_TREE_WARM_AHEAD: usize = 64;

pub(super) struct ExplorerHostPlugin;

impl Plugin for ExplorerHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((TreePlugin, PanelPlugin, ExplorerEntryPlugin, SearchPlugin))
            .add_plugins(UiIpcEventPlugin::<(
                ExplorerTreeToggle,
                ExplorerTreePrefetch,
                ExplorerTreeRefresh,
                ExplorerRevealCurrent,
                ExplorerPanelSetVisible,
                ExplorerPanelViewSet,
                ExplorerPanelViewportWidth,
                ExplorerPanelWidth,
                ExplorerOpenEditorsToggle,
                ExplorerFilesToggle,
                ExplorerOutlineToggle,
            )>::default())
            .add_plugins(UiIpcEventPlugin::<(ExplorerCollapseAll,)>::default());
    }
}

#[derive(EntityEvent)]
struct RevealCurrent {
    #[event_target]
    entity: Entity,
    reveal: vmux_ecs::event::ExplorerReveal,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ExplorerPanelSent;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct ExplorerTreeDirty;

#[derive(Component, Clone, Copy)]
struct ExplorerPanelDefaults {
    default_visible: bool,
    width: u32,
    loaded: bool,
}

#[derive(Component)]
pub(super) struct ExplorerTree {
    pub(super) root: PathBuf,
    pub(super) used: std::time::Instant,
    pub(super) generation: u64,
}

impl From<PathBuf> for ExplorerTree {
    fn from(root: PathBuf) -> Self {
        Self {
            root,
            used: vmux_ecs::time::Clock::real().now(),
            generation: 0,
        }
    }
}

pub(super) struct ExplorerTreeTouched;

impl From<(&mut ExplorerTree, Option<&vmux_ecs::time::Clock>)> for ExplorerTreeTouched {
    fn from((tree, clock): (&mut ExplorerTree, Option<&vmux_ecs::time::Clock>)) -> Self {
        let fallback = vmux_ecs::time::Clock::real();
        tree.used = (clock.unwrap_or(&fallback)).now();
        Self
    }
}

#[derive(Component)]
pub(super) struct ExplorerDirectoryEntries(pub(super) Vec<FileDirEntry>);

#[derive(Component, Clone, Copy, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub(super) struct ExplorerDirectoryLoading {
    pub(super) generation: u64,
}

#[derive(Event, Clone, Copy)]
pub(super) struct ExplorerTreeChanged(pub(super) Entity);

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
#[relationship(relationship_target = ExplorerTreeUsers)]
struct UsesExplorerTree(Entity);

#[derive(Component, Debug)]
#[relationship_target(relationship = UsesExplorerTree)]
struct ExplorerTreeUsers(Vec<Entity>);

#[derive(Component, Default)]
pub(super) struct ExplorerFocusState {
    pub(super) focus_path: Option<PathBuf>,
    pub(super) focus_revision: u64,
}
