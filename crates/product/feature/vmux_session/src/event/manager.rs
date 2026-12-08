#[vmux_api::ui_event(Default)]
pub struct SessionsCreate {
    pub name: String,
    pub description: String,
    pub cwd: String,
}

#[vmux_api::ui_event(Default)]
pub struct SessionsChooseDirectory {
    pub current_dir: String,
}

#[vmux_api::ui_event(Default)]
pub struct SessionsRename {
    pub id: String,
    pub name: String,
}

#[vmux_api::ui_event(Default)]
pub struct SessionsDescriptionUpdate {
    pub id: String,
    pub description: String,
}

#[vmux_api::ui_event(Default)]
pub struct SessionsStageChange {
    pub id: String,
    pub kind: String,
    pub sid: String,
    pub stage: String,
}

#[vmux_api::ui_event(Default)]
pub struct SessionsArchive {
    pub ids: Vec<String>,
    pub archived: bool,
}

#[vmux_api::ui_event(Default)]
pub struct SessionsCleanup {
    pub ids: Vec<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct ProviderSessionTarget {
    pub kind: String,
    pub sid: String,
}

#[vmux_api::ui_event(Default)]
pub struct SessionsRestoreDeleted {
    pub sessions: Vec<ProviderSessionTarget>,
}

#[vmux_api::ui_event]
pub struct ManagerQueryChanged {
    pub query: String,
}

#[vmux_api::ui_event]
pub struct ManagerFilterAdded {
    pub filter: crate::manager::SessionFilter,
}

#[vmux_api::ui_event]
pub struct ManagerFilterRemoved {
    pub id: u64,
}

#[vmux_api::ui_event]
pub struct ManagerCategorySelected {
    pub stage: Option<String>,
    pub archived: bool,
}

#[vmux_api::ui_event]
pub struct ManagerModeChanged {
    pub grid: bool,
}

#[vmux_api::ui_event]
pub struct ManagerSelectionChanged {
    pub id: String,
    pub selected: bool,
}

#[vmux_api::ui_event]
pub struct ManagerSelectionCleared;

#[vmux_api::ui_event]
pub struct ManagerDateFilterAdded {
    pub comparison: crate::manager::UpdatedComparison,
    pub value: String,
}

#[vmux_api::ui_event]
pub struct ManagerWithinFilterAdded {
    pub days: u64,
}

#[vmux_api::contract(Default, Eq)]
pub struct SessionDirectorySelection {
    pub revision: u64,
    pub path: String,
}

#[vmux_api::contract(Default, Eq)]
#[derive(bevy_ecs::prelude::Resource)]
pub struct SessionRepositories {
    pub ready: bool,
    pub sessions: Vec<SessionRepository>,
}

#[derive(Clone, Copy)]
pub struct SessionRepositoriesOps<'a>(pub &'a SessionRepositories);

impl SessionRepositoriesOps<'_> {
    pub fn get(self, id: &str) -> Option<SessionRepository> {
        self.0
            .sessions
            .iter()
            .find(|repository| repository.id == id)
            .cloned()
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct SessionRepository {
    #[serde(default)]
    pub project_identity: String,
    pub id: String,
    pub project: String,
    pub project_url: String,
    pub branch: String,
    pub url: String,
}

#[vmux_api::ui_event(Default)]
pub struct SessionsOpen {
    pub id: String,
}

#[vmux_api::ui_event(Default)]
pub struct SessionsCompare {
    pub prompt: String,
    pub agents: Vec<String>,
    pub cwd: String,
}
