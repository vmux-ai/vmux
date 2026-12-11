use vmux_api::{BinEvent, PageReady};
use vmux_tui_dom::{TuiKeyCode, TuiKeyEvent};

pub(super) struct EncodedKey(pub(super) TuiKeyEvent);

impl EncodedKey {
    pub(super) fn encode(self) -> Option<(String, bool)> {
        let ctrl = self.0.modifiers.ctrl;
        let label = match self.0.code {
            TuiKeyCode::Char(ch) => ch.to_string(),
            TuiKeyCode::Enter => "Enter".to_string(),
            TuiKeyCode::Backspace => "Backspace".to_string(),
            TuiKeyCode::Esc => "Escape".to_string(),
            TuiKeyCode::Tab => "Tab".to_string(),
            TuiKeyCode::Up => "Up".to_string(),
            TuiKeyCode::Down => "Down".to_string(),
            TuiKeyCode::Left => "Left".to_string(),
            TuiKeyCode::Right => "Right".to_string(),
            _ => return None,
        };
        Some((label, ctrl))
    }
}

pub const EDITOR_PAGE_URL: &str = "vmux://editor/";
pub const FILE_PAGE_PREFIX: &str = "file://";
pub const KNOWLEDGE_PAGE_URL: &str = "vmux://knowledge/";
pub const TASKS_PAGE_URL: &str = "vmux://tasks/";
pub const WORKFLOWS_PAGE_URL: &str = "vmux://workflows/";
pub const CONTAINERS_PAGE_URL: &str = "vmux://vm/";

pub const WORKSPACE_PAGE_PERMISSIONS: &[&str] = &[
    PageReady::PERMISSION,
    EditorTuiUiState::PERMISSION,
    EditorTuiInitRequest::PERMISSION,
    EditorTuiKeyRequest::PERMISSION,
    EditorTuiOpenFileRequest::PERMISSION,
    KnowledgeTuiUiState::PERMISSION,
    KnowledgeTuiInitRequest::PERMISSION,
    KnowledgeTuiKeyRequest::PERMISSION,
    TasksTuiUiState::PERMISSION,
    TasksTuiInitRequest::PERMISSION,
    TasksTuiKeyRequest::PERMISSION,
    WorkflowsTuiUiState::PERMISSION,
    WorkflowsTuiInitRequest::PERMISSION,
    WorkflowsTuiKeyRequest::PERMISSION,
    ContainersTuiUiState::PERMISSION,
    ContainersTuiInitRequest::PERMISSION,
    ContainersTuiKeyRequest::PERMISSION,
];

#[vmux_api::contract(Copy, Default, Eq)]
pub enum EditorMode {
    #[default]
    Normal,
    Insert,
    Search,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct EditorTuiUiState {
    pub workspace: String,
    pub active_file: String,
    pub files: Vec<String>,
    pub selected_file: usize,
    pub sidebar_open: bool,
    pub focus_sidebar: bool,
    pub mode: EditorMode,
    pub lines: Vec<String>,
    pub cursor_line: usize,
    pub cursor_col: usize,
    pub scroll_top: usize,
    pub dirty: bool,
    pub search_query: String,
    pub status_message: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct EditorTuiInitRequest {
    pub workspace: String,
    pub file: Option<String>,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct EditorTuiOpenFileRequest {
    pub path: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct EditorTuiKeyRequest {
    pub key: String,
    pub ctrl: bool,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct KnowledgeTuiUiState {
    pub root: String,
    pub notes: Vec<String>,
    pub selected: usize,
    pub filter: String,
    pub filtering: bool,
    pub content: String,
    pub scroll_top: usize,
    pub status_message: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct KnowledgeTuiInitRequest {
    pub root: Option<String>,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct KnowledgeTuiKeyRequest {
    pub key: String,
    pub ctrl: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct TuiTaskRow {
    pub id: String,
    pub filename: String,
    pub title: String,
    pub status: String,
    pub priority: String,
    pub branch: String,
    pub body: String,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct TasksTuiUiState {
    pub workspace: String,
    pub tasks: Vec<TuiTaskRow>,
    pub selected: usize,
    pub status_message: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct TasksTuiInitRequest {
    pub workspace: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct TasksTuiKeyRequest {
    pub key: String,
    pub ctrl: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct TuiWorkflowRow {
    pub name: String,
    pub path: String,
    pub summary: String,
    pub body: String,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct WorkflowsTuiUiState {
    pub workspace: String,
    pub workflows: Vec<TuiWorkflowRow>,
    pub selected: usize,
    pub status_message: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct WorkflowsTuiInitRequest {
    pub workspace: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct WorkflowsTuiKeyRequest {
    pub key: String,
    pub ctrl: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct TuiContainerRow {
    pub id: String,
    pub name: String,
    pub image: String,
    pub status: String,
}

#[vmux_api::ui_state(Default, Eq)]
pub struct ContainersTuiUiState {
    pub containers: Vec<TuiContainerRow>,
    pub selected: usize,
    pub logs: Vec<String>,
    pub status_message: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct ContainersTuiInitRequest;

#[vmux_api::ui_event(Default, Eq)]
pub struct ContainersTuiKeyRequest {
    pub key: String,
    pub ctrl: bool,
}
