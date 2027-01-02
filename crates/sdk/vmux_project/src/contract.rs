use bevy_ecs::prelude::Message;
use vmux_api::{BinEvent, UiEvent};

use crate::Id;

#[vmux_api::contract(Default, Eq)]
pub struct Entry {
    pub id: Id,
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

impl<'a> From<&'a Entry> for &'a str {
    fn from(entry: &'a Entry) -> Self {
        if !entry.identity.is_empty() {
            return &entry.identity;
        }
        if !entry.id.0.trim().is_empty() {
            return &entry.id.0;
        }
        if !entry.path.trim().is_empty() {
            return &entry.path;
        }
        if !entry.url.trim().is_empty() {
            return &entry.url;
        }
        &entry.name
    }
}

#[vmux_api::contract(Default, Eq)]
pub struct CatalogView {
    pub entries: Vec<Entry>,
    pub operation_pending: bool,
}

#[vmux_api::contract(Default, Eq)]
pub enum View {
    #[default]
    Loading,
    Catalog(CatalogView),
    Detail(DetailView),
    Error(String),
}

#[vmux_api::contract(Default, Eq)]
pub struct DetailView {
    pub id: Id,
    #[serde(default)]
    pub identity: String,
    pub name: String,
    pub path: String,
    pub choices: Vec<Entry>,
    pub choices_pending: bool,
    pub repository: Option<String>,
    pub revision: u64,
}

#[vmux_api::ui_state(Default, Eq, version = 5)]
pub struct ProjectsUiState {
    pub view: View,
    pub collection_view: vmux_ecs::CollectionView,
}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct CreateRequest {
    pub name: String,
}

impl BinEvent for CreateRequest {
    const ID: &'static str = "project_create@1";
    const NAME: &'static str = "project_create";
    const PERMISSION: &'static str = "ProjectCreateRequest";
}

impl UiEvent for CreateRequest {}

#[vmux_api::contract]
#[derive(Message)]
pub struct ImportRequest;

impl BinEvent for ImportRequest {
    const ID: &'static str = "project_import@1";
    const NAME: &'static str = "project_import";
    const PERMISSION: &'static str = "ProjectImportRequest";
}

impl UiEvent for ImportRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct CloneRequest {
    pub repository: String,
}

impl BinEvent for CloneRequest {
    const ID: &'static str = "project_clone@1";
    const NAME: &'static str = "project_clone";
    const PERMISSION: &'static str = "ProjectCloneRequest";
}

impl UiEvent for CloneRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ArchiveRequest {
    pub url: String,
    pub archived: bool,
}

impl BinEvent for ArchiveRequest {
    const ID: &'static str = "project_archive@1";
    const NAME: &'static str = "project_archive";
    const PERMISSION: &'static str = "ProjectArchiveRequest";
}

impl UiEvent for ArchiveRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct DeleteRequest {
    pub url: String,
}

impl BinEvent for DeleteRequest {
    const ID: &'static str = "project_delete@1";
    const NAME: &'static str = "project_delete";
    const PERMISSION: &'static str = "ProjectDeleteRequest";
}

impl UiEvent for DeleteRequest {}

#[vmux_api::contract(Copy, Eq)]
#[derive(Message)]
pub struct CollectionViewRequest {
    pub view: vmux_ecs::CollectionView,
}

impl BinEvent for CollectionViewRequest {
    const ID: &'static str = "project_collection_view@1";
    const NAME: &'static str = "project_collection_view";
    const PERMISSION: &'static str = "ProjectCollectionViewRequest";
}

impl UiEvent for CollectionViewRequest {}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum SourceKind {
    #[default]
    New,
    Local,
    Github,
}

#[vmux_api::contract(Eq)]
pub enum Source {
    New,
    Local(String),
    Github(String),
}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct FormOpenRequest {
    pub project: Option<Entry>,
}

impl BinEvent for FormOpenRequest {
    const ID: &'static str = "project_form_open@1";
    const NAME: &'static str = "project_form_open";
    const PERMISSION: &'static str = "ProjectFormOpenRequest";
}

impl UiEvent for FormOpenRequest {}

#[vmux_api::contract]
#[derive(Message)]
pub struct FormCloseRequest;

impl BinEvent for FormCloseRequest {
    const ID: &'static str = "project_form_close@1";
    const NAME: &'static str = "project_form_close";
    const PERMISSION: &'static str = "ProjectFormCloseRequest";
}

impl UiEvent for FormCloseRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct FormNameRequest {
    pub name: String,
}

impl BinEvent for FormNameRequest {
    const ID: &'static str = "project_form_name@1";
    const NAME: &'static str = "project_form_name";
    const PERMISSION: &'static str = "ProjectFormNameRequest";
}

impl UiEvent for FormNameRequest {}

#[vmux_api::contract(Copy, Eq)]
#[derive(Message)]
pub struct FormSourceRequest {
    pub source: SourceKind,
}

impl BinEvent for FormSourceRequest {
    const ID: &'static str = "project_form_source@1";
    const NAME: &'static str = "project_form_source";
    const PERMISSION: &'static str = "ProjectFormSourceRequest";
}

impl UiEvent for FormSourceRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct FormRepositoryRequest {
    pub repository: String,
}

impl BinEvent for FormRepositoryRequest {
    const ID: &'static str = "project_form_repository@1";
    const NAME: &'static str = "project_form_repository";
    const PERMISSION: &'static str = "ProjectFormRepositoryRequest";
}

impl UiEvent for FormRepositoryRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct ActionMenuRequest {
    pub url: Option<String>,
}

impl BinEvent for ActionMenuRequest {
    const ID: &'static str = "project_action_menu@1";
    const NAME: &'static str = "project_action_menu";
    const PERMISSION: &'static str = "ProjectActionMenuRequest";
}

impl UiEvent for ActionMenuRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct DeleteConfirmRequest {
    pub url: Option<String>,
}

impl BinEvent for DeleteConfirmRequest {
    const ID: &'static str = "project_delete_confirm@1";
    const NAME: &'static str = "project_delete_confirm";
    const PERMISSION: &'static str = "ProjectDeleteConfirmRequest";
}

impl UiEvent for DeleteConfirmRequest {}

#[vmux_api::contract(Copy, Eq)]
#[derive(Message)]
pub struct SessionsViewRequest {
    pub view: vmux_ecs::CollectionView,
}

impl BinEvent for SessionsViewRequest {
    const ID: &'static str = "project_sessions_view@1";
    const NAME: &'static str = "project_sessions_view";
    const PERMISSION: &'static str = "ProjectSessionsViewRequest";
}

impl UiEvent for SessionsViewRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct SaveRequest {
    pub request_id: String,
    pub project: Option<Id>,
    pub revision: u64,
    pub name: String,
    pub source: Source,
}

impl BinEvent for SaveRequest {
    const ID: &'static str = "project_save@1";
    const NAME: &'static str = "project_save";
    const PERMISSION: &'static str = "ProjectSaveRequest";
}

impl UiEvent for SaveRequest {}

#[vmux_api::contract(Eq)]
#[derive(Message)]
pub struct FolderPickRequest {
    pub request_id: String,
    pub directory: String,
}

impl BinEvent for FolderPickRequest {
    const ID: &'static str = "project_folder_pick@1";
    const NAME: &'static str = "project_folder_pick";
    const PERMISSION: &'static str = "ProjectFolderPickRequest";
}

impl UiEvent for FolderPickRequest {}

#[vmux_api::ui_state(Default, Eq)]
pub struct FormUiState {
    pub request_id: String,
    pub folder: Option<String>,
    pub pending: bool,
    pub error: Option<String>,
    pub saved: Option<Id>,
    pub open: bool,
    pub editing: Option<Id>,
    pub revision: u64,
    pub name: String,
    pub directory: String,
    pub repository: String,
    pub source: SourceKind,
    pub name_edited: bool,
    pub menu_open: Option<String>,
    pub confirm_delete: Option<String>,
    pub sessions_view: vmux_ecs::CollectionView,
}
