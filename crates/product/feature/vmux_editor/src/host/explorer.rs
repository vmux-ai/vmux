use std::collections::HashSet;
use std::path::{Path, PathBuf};
use vmux_ecs::UiIpcEventPlugin;

use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::event::{
    ExplorerCloseEditor, ExplorerCollapseAll, ExplorerFilesToggle, ExplorerOpenEditorsToggle,
    ExplorerOutlineToggle, ExplorerPanelSetVisible, ExplorerPanelViewSet,
    ExplorerPanelViewportWidth, ExplorerPanelWidth, ExplorerRevealCurrent, ExplorerTreePrefetch,
    ExplorerTreeRefresh, ExplorerTreeToggle, FileDirEntry,
};

use entry::ExplorerEntryPlugin;
use outline::OutlinePlugin;
pub(crate) use outline::OutlineRows;
use panel::PanelPlugin;
pub use panel::StackExplorerVisibility;
pub(crate) use panel::{ExplorerFindInFilesRequest, ExplorerRevealRequest, ExplorerToggleRequest};
pub use search::GlobalSearchRequest;
use search::SearchPlugin;
pub(crate) use search::{
    ExplorerSearchCancelRequest, ExplorerSearchCompleted, ExplorerSearchQuery,
    ExplorerSearchRunRequest,
};
use tree::{ExplorerTreeDirRefresh, ExplorerTreeLookup, ExplorerTreeSubtreeEvict, TreePlugin};

pub(crate) use tabs::{ArchivedEditorState, RestoreEditors};
mod entry;
mod fs;
mod outline;
mod panel;
mod search;
mod tabs;
mod tree;

#[cfg(test)]
mod tests;

pub(super) struct ExplorerPlugin;

impl Plugin for ExplorerPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            TreePlugin,
            PanelPlugin,
            ExplorerEntryPlugin,
            OutlinePlugin,
            SearchPlugin,
            TabsPlugin,
        ))
        .add_plugins(UiIpcEventPlugin::<(
            ExplorerTreeToggle,
            ExplorerTreePrefetch,
            ExplorerTreeRefresh,
            ExplorerRevealCurrent,
            ExplorerCloseEditor,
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

pub(super) struct TabsPlugin;

#[derive(EntityEvent)]
struct RevealCurrent {
    #[event_target]
    entity: Entity,
    reveal: vmux_ecs::event::ExplorerReveal,
}

#[derive(Message, Clone)]
pub(super) struct ExplorerDirsChanged(pub(super) HashSet<PathBuf>);

#[derive(Component)]
pub(super) struct OutlineDirty;

#[derive(Component)]
pub(super) struct ExplorerPanelSent;

#[derive(Component)]
pub(super) struct OpenEditorsDirty;

#[derive(Component)]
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

impl ExplorerTree {
    const IDLE_CAPACITY: usize = 4;
    const WARM_AHEAD: usize = 64;

    fn new(root: PathBuf) -> Self {
        Self {
            root,
            used: std::time::Instant::now(),
            generation: 0,
        }
    }
}

pub(super) struct ExplorerTreeTouched;

impl From<(&mut ExplorerTree, Option<&vmux_ecs::time::Clock>)> for ExplorerTreeTouched {
    fn from((tree, clock): (&mut ExplorerTree, Option<&vmux_ecs::time::Clock>)) -> Self {
        let fallback = vmux_ecs::time::Clock::real();
        tree.used = vmux_ecs::time::ClockOps(clock.unwrap_or(&fallback)).now();
        Self
    }
}

pub(super) struct ExplorerTreeGeneration(pub(super) u64);

impl From<&mut ExplorerTree> for ExplorerTreeGeneration {
    fn from(tree: &mut ExplorerTree) -> Self {
        tree.generation = tree.generation.wrapping_add(1).max(1);
        Self(tree.generation)
    }
}

#[derive(Component)]
pub(crate) struct ExplorerDirectory {
    pub(crate) path: PathBuf,
}

#[derive(Component)]
pub(crate) struct ExplorerDirectoryExpanded;

#[derive(Component)]
pub(super) struct ExplorerDirectoryEntries(pub(super) Vec<FileDirEntry>);

#[derive(Component, Clone, Copy, PartialEq, Eq)]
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
pub(super) struct ExplorerState {
    pub(crate) open_editors: Vec<PathBuf>,
    focus_path: Option<PathBuf>,
    focus_revision: u64,
    active_editor: Option<PathBuf>,
    active_editor_is_dir: bool,
}

pub(super) struct OpenEditorNoted;

impl From<(&mut ExplorerState, &Path)> for OpenEditorNoted {
    fn from((state, path): (&mut ExplorerState, &Path)) -> Self {
        if !state.open_editors.iter().any(|open| open == path) {
            state.open_editors.push(path.to_path_buf());
        }
        Self
    }
}

pub(super) struct ExplorerFocusEffect(pub(super) vmux_ecs::event::ExplorerFocusEvent);

impl From<(&mut ExplorerState, &Path, vmux_ecs::event::ExplorerReveal)> for ExplorerFocusEffect {
    fn from(
        (state, path, reveal): (&mut ExplorerState, &Path, vmux_ecs::event::ExplorerReveal),
    ) -> Self {
        state.focus_revision = state.focus_revision.wrapping_add(1).max(1);
        Self(vmux_ecs::event::ExplorerFocusEvent {
            revision: state.focus_revision,
            path: path.to_string_lossy().into_owned(),
            reveal,
        })
    }
}

pub(super) struct ClosedEditorNext(pub(super) Option<PathBuf>);

impl From<(&mut ExplorerState, &Path)> for ClosedEditorNext {
    fn from((state, path): (&mut ExplorerState, &Path)) -> Self {
        let Some(at) = state.open_editors.iter().position(|open| open == path) else {
            return Self(None);
        };
        state.open_editors.remove(at);
        let neighbour = at.min(state.open_editors.len().saturating_sub(1));
        Self(state.open_editors.get(neighbour).cloned())
    }
}
