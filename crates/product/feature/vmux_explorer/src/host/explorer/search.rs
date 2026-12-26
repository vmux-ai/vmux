use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::UiIpcEventPlugin;
pub use vmux_ecs::event::GlobalSearchRequest;
use vmux_ecs::event::{
    ExplorerGoto, ExplorerSearchClear, ExplorerSearchCollapseAll, ExplorerSearchDraftRequest,
    ExplorerSearchFile, ExplorerSearchGroupToggle, ExplorerSearchOpen, ExplorerSearchRequest,
};

mod execution;
mod input;
#[cfg(test)]
mod tests;

const GLOBAL_SEARCH_RETRY_LIMIT: u8 = 120;

pub(super) struct SearchPlugin;

impl Plugin for SearchPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<GlobalSearchRequest>().add_plugins((
            UiIpcEventPlugin::<(
                ExplorerGoto,
                ExplorerSearchOpen,
                ExplorerSearchGroupToggle,
                ExplorerSearchCollapseAll,
                ExplorerSearchClear,
                ExplorerSearchDraftRequest,
                ExplorerSearchRequest,
            )>::default(),
            execution::ExecutionPlugin,
            input::InputPlugin,
        ));
    }
}

#[derive(Component, Default, Clone, PartialEq, Eq)]
pub(crate) struct ExplorerSearchQuery {
    pub(crate) query: String,
    pub(crate) regex: bool,
    pub(crate) case_sensitive: bool,
    pub(crate) whole_word: bool,
    pub(crate) generation: u64,
}

#[derive(Component, Default, Clone)]
struct ExplorerSearchResults {
    generation: u64,
    root: String,
    files: Vec<ExplorerSearchFile>,
    capped: bool,
    collapsed: Vec<String>,
    opened: String,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct GlobalSearchDirty;

#[derive(Component)]
struct PendingGlobalSearch {
    request: GlobalSearchRequest,
    retries_left: u8,
}

impl From<GlobalSearchRequest> for PendingGlobalSearch {
    fn from(request: GlobalSearchRequest) -> Self {
        Self {
            request,
            retries_left: GLOBAL_SEARCH_RETRY_LIMIT,
        }
    }
}
