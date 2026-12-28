use bevy_ecs::prelude::Message;
use vmux_api::{BinEvent, UiEvent};

use crate::ProjectId;

#[vmux_api::contract(Default, Eq)]
pub struct ProjectEntry {
    pub id: ProjectId,
    #[serde(default)]
    pub identity: String,
    pub name: String,
    pub source: String,
    pub path: String,
    pub url: String,
    pub branch: String,
    pub base_ref: String,
    pub is_worktree: bool,
    pub uncommitted: u32,
    pub ahead: u32,
    pub ongoing_sessions: u32,
    pub stale_sessions: u32,
    pub archived: bool,
    pub repository: Option<String>,
    pub revision: u64,
}

impl ProjectEntry {
    pub fn identity_seed(&self) -> &str {
        if !self.identity.is_empty() {
            return &self.identity;
        }
        if !self.id.0.trim().is_empty() {
            return &self.id.0;
        }
        if !self.path.trim().is_empty() {
            return &self.path;
        }
        if !self.url.trim().is_empty() {
            return &self.url;
        }
        &self.name
    }

    pub fn matches(&self, needle: &str) -> bool {
        needle.is_empty()
            || self.name.to_ascii_lowercase().contains(needle)
            || self.source.to_ascii_lowercase().contains(needle)
            || self.path.to_ascii_lowercase().contains(needle)
            || self.branch.to_ascii_lowercase().contains(needle)
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct ProjectCatalogView {
    pub entries: Vec<ProjectEntry>,
    pub operation_pending: bool,
}

#[vmux_api::contract(Default, Eq)]
pub enum ProjectView {
    #[default]
    Loading,
    Catalog(ProjectCatalogView),
    Detail(ProjectDetailView),
    Error(String),
}

#[vmux_api::contract(Default, Eq)]
pub struct ProjectDetailView {
    pub id: ProjectId,
    #[serde(default)]
    pub identity: String,
    pub name: String,
    pub path: String,
    pub choices: Vec<ProjectEntry>,
    pub choices_pending: bool,
    pub repository: Option<String>,
    pub revision: u64,
}

#[vmux_api::ui_state(Default, Eq, version = 5)]
pub struct ProjectUiState {
    pub view: ProjectView,
    pub collection_view: vmux_ecs::CollectionView,
}

#[cfg(not(target_os = "ios"))]
impl ProjectUiState {
    pub fn identified(mut self) -> Self {
        let entries = match &mut self.view {
            ProjectView::Catalog(catalog) => &mut catalog.entries,
            ProjectView::Detail(detail) => {
                detail.identity = detail.id.0.clone();
                &mut detail.choices
            }
            ProjectView::Loading | ProjectView::Error(_) => return self,
        };
        for entry in entries {
            entry.identity = entry.id.0.clone();
        }
        self
    }

    pub fn choices(&self) -> Vec<ProjectEntry> {
        match &self.view {
            ProjectView::Catalog(catalog) => catalog.entries.clone(),
            ProjectView::Detail(detail) => detail.choices.clone(),
            ProjectView::Loading | ProjectView::Error(_) => Vec::new(),
        }
    }

    pub fn pending(mut self) -> Self {
        if let ProjectView::Catalog(catalog) = &mut self.view {
            catalog.operation_pending = true;
        }
        self
    }
}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ProjectCreateRequest {
    pub name: String,
}

impl BinEvent for ProjectCreateRequest {
    const ID: &'static str = "project_create@1";
    const NAME: &'static str = "project_create";
    const PERMISSION: &'static str = "ProjectCreateRequest";
}

impl UiEvent for ProjectCreateRequest {}

#[vmux_api::contract]
#[derive(Message)]
pub struct ProjectImportRequest;

impl BinEvent for ProjectImportRequest {
    const ID: &'static str = "project_import@1";
    const NAME: &'static str = "project_import";
    const PERMISSION: &'static str = "ProjectImportRequest";
}

impl UiEvent for ProjectImportRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ProjectCloneRequest {
    pub repository: String,
}

impl BinEvent for ProjectCloneRequest {
    const ID: &'static str = "project_clone@1";
    const NAME: &'static str = "project_clone";
    const PERMISSION: &'static str = "ProjectCloneRequest";
}

impl UiEvent for ProjectCloneRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ProjectArchiveRequest {
    pub url: String,
    pub archived: bool,
}

impl BinEvent for ProjectArchiveRequest {
    const ID: &'static str = "project_archive@1";
    const NAME: &'static str = "project_archive";
    const PERMISSION: &'static str = "ProjectArchiveRequest";
}

impl UiEvent for ProjectArchiveRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ProjectDeleteRequest {
    pub url: String,
}

impl BinEvent for ProjectDeleteRequest {
    const ID: &'static str = "project_delete@1";
    const NAME: &'static str = "project_delete";
    const PERMISSION: &'static str = "ProjectDeleteRequest";
}

impl UiEvent for ProjectDeleteRequest {}

#[vmux_api::contract(Copy, Eq)]
#[derive(Message)]
pub struct ProjectCollectionViewRequest {
    pub view: vmux_ecs::CollectionView,
}

impl BinEvent for ProjectCollectionViewRequest {
    const ID: &'static str = "project_collection_view@1";
    const NAME: &'static str = "project_collection_view";
    const PERMISSION: &'static str = "ProjectCollectionViewRequest";
}

impl UiEvent for ProjectCollectionViewRequest {}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum ProjectSourceKind {
    #[default]
    New,
    Local,
    Github,
}

#[vmux_api::contract(Eq)]
pub enum ProjectSource {
    New,
    Local(String),
    Github(String),
}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ProjectFormOpenRequest {
    pub project: Option<ProjectEntry>,
}

impl BinEvent for ProjectFormOpenRequest {
    const ID: &'static str = "project_form_open@1";
    const NAME: &'static str = "project_form_open";
    const PERMISSION: &'static str = "ProjectFormOpenRequest";
}

impl UiEvent for ProjectFormOpenRequest {}

#[vmux_api::contract]
#[derive(Message)]
pub struct ProjectFormCloseRequest;

impl BinEvent for ProjectFormCloseRequest {
    const ID: &'static str = "project_form_close@1";
    const NAME: &'static str = "project_form_close";
    const PERMISSION: &'static str = "ProjectFormCloseRequest";
}

impl UiEvent for ProjectFormCloseRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ProjectFormNameRequest {
    pub name: String,
}

impl BinEvent for ProjectFormNameRequest {
    const ID: &'static str = "project_form_name@1";
    const NAME: &'static str = "project_form_name";
    const PERMISSION: &'static str = "ProjectFormNameRequest";
}

impl UiEvent for ProjectFormNameRequest {}

#[vmux_api::contract(Copy, Eq)]
#[derive(Message)]
pub struct ProjectFormSourceRequest {
    pub source: ProjectSourceKind,
}

impl BinEvent for ProjectFormSourceRequest {
    const ID: &'static str = "project_form_source@1";
    const NAME: &'static str = "project_form_source";
    const PERMISSION: &'static str = "ProjectFormSourceRequest";
}

impl UiEvent for ProjectFormSourceRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ProjectFormRepositoryRequest {
    pub repository: String,
}

impl BinEvent for ProjectFormRepositoryRequest {
    const ID: &'static str = "project_form_repository@1";
    const NAME: &'static str = "project_form_repository";
    const PERMISSION: &'static str = "ProjectFormRepositoryRequest";
}

impl UiEvent for ProjectFormRepositoryRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ProjectActionMenuRequest {
    pub url: Option<String>,
}

impl BinEvent for ProjectActionMenuRequest {
    const ID: &'static str = "project_action_menu@1";
    const NAME: &'static str = "project_action_menu";
    const PERMISSION: &'static str = "ProjectActionMenuRequest";
}

impl UiEvent for ProjectActionMenuRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ProjectDeleteConfirmRequest {
    pub url: Option<String>,
}

impl BinEvent for ProjectDeleteConfirmRequest {
    const ID: &'static str = "project_delete_confirm@1";
    const NAME: &'static str = "project_delete_confirm";
    const PERMISSION: &'static str = "ProjectDeleteConfirmRequest";
}

impl UiEvent for ProjectDeleteConfirmRequest {}

#[vmux_api::contract(Copy, Eq)]
#[derive(Message)]
pub struct ProjectSessionsViewRequest {
    pub view: vmux_ecs::CollectionView,
}

impl BinEvent for ProjectSessionsViewRequest {
    const ID: &'static str = "project_sessions_view@1";
    const NAME: &'static str = "project_sessions_view";
    const PERMISSION: &'static str = "ProjectSessionsViewRequest";
}

impl UiEvent for ProjectSessionsViewRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ProjectSaveRequest {
    pub request_id: String,
    pub project: Option<ProjectId>,
    pub revision: u64,
    pub name: String,
    pub source: ProjectSource,
}

impl BinEvent for ProjectSaveRequest {
    const ID: &'static str = "project_save@1";
    const NAME: &'static str = "project_save";
    const PERMISSION: &'static str = "ProjectSaveRequest";
}

impl UiEvent for ProjectSaveRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ProjectFolderPickRequest {
    pub request_id: String,
    pub directory: String,
}

impl BinEvent for ProjectFolderPickRequest {
    const ID: &'static str = "project_folder_pick@1";
    const NAME: &'static str = "project_folder_pick";
    const PERMISSION: &'static str = "ProjectFolderPickRequest";
}

impl UiEvent for ProjectFolderPickRequest {}

#[vmux_api::ui_state(Default, Eq)]
pub struct ProjectFormUiState {
    pub request_id: String,
    pub folder: Option<String>,
    pub pending: bool,
    pub error: Option<String>,
    pub saved: Option<ProjectId>,
    pub open: bool,
    pub editing: Option<ProjectId>,
    pub revision: u64,
    pub name: String,
    pub directory: String,
    pub repository: String,
    pub source: ProjectSourceKind,
    pub name_edited: bool,
    pub menu_open: Option<String>,
    pub confirm_delete: Option<String>,
    pub sessions_view: vmux_ecs::CollectionView,
}
