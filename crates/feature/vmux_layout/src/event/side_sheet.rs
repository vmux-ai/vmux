use vmux_api::PageIcon;
use vmux_api::bookmark::{BookmarkFolderChoice, BookmarkRow};
use vmux_ecs::PageMetadata;

#[vmux_api::contract(Default)]
pub struct PaneTreeState {
    pub panes: Vec<PaneNode>,
}

#[vmux_api::contract(Copy, Eq)]
pub struct StackRevealTarget {
    pub pane_id: u64,
    pub stack_id: u64,
    pub revision: u64,
}

#[vmux_api::contract(Default)]
pub struct SideSheetState {
    pub active_space: Option<vmux_ecs::event::space::SpaceRow>,
    pub active_pane: Option<SideSheetPane>,
    pub active_page: Option<StackNode>,
    pub reveal: Option<StackRevealTarget>,
    #[serde(default)]
    pub panes: Vec<SideSheetPane>,
}

#[vmux_api::contract(Default, Eq)]
pub struct BookmarkUiState {
    pub pins: Vec<BookmarkPinState>,
    pub rows: Vec<BookmarkTreeState>,
    pub folders: Vec<BookmarkFolderChoice>,
    pub active_page: Option<PageMetadata>,
}

#[vmux_api::contract(Eq)]
pub struct BookmarkPinState {
    pub row: BookmarkRow,
    pub active: bool,
}

#[vmux_api::contract(Eq)]
pub enum BookmarkTreeState {
    Folder(BookmarkFolderState),
    Entry(BookmarkEntryState),
}

#[vmux_api::contract(Eq)]
pub struct BookmarkFolderState {
    pub uuid: String,
    pub name: String,
    pub collapsed: bool,
    pub depth: u32,
    pub child_count: u32,
    pub move_to_root: bool,
    pub move_targets: Vec<BookmarkFolderChoice>,
}

#[vmux_api::contract(Eq)]
pub struct BookmarkEntryState {
    pub row: BookmarkRow,
    pub depth: u32,
    pub move_to_root: bool,
    pub move_targets: Vec<BookmarkFolderChoice>,
}

#[vmux_api::contract]
pub struct SideSheetPane {
    pub id: u64,
    pub is_active: bool,
    pub collapsed: bool,
    pub bookmarks_expanded: bool,
    pub any_loading: bool,
    pub collapsed_stack: Option<StackNode>,
    pub stacks: Vec<StackNode>,
}

#[vmux_api::contract]
pub struct PaneNode {
    pub id: u64,
    pub is_active: bool,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub bookmarks_expanded: bool,
    pub stacks: Vec<StackNode>,
}

#[vmux_api::contract]
pub struct StackNode {
    pub id: u64,
    #[serde(default)]
    pub agent_id: Option<String>,
    pub title: String,
    pub url: String,
    #[serde(default)]
    pub icon: PageIcon,
    #[serde(default)]
    pub is_active: bool,
    #[serde(default)]
    pub is_loading: bool,
    #[serde(default)]
    pub is_dirty: bool,
    #[serde(default)]
    pub bg_color: Option<String>,
}

#[vmux_api::ui_event(Eq)]
pub struct SideSheetStackActivateRequest {
    pub pane_id: u64,
    pub stack_id: u64,
}

#[vmux_api::ui_event(Eq)]
pub struct SideSheetStackCloseRequest {
    pub pane_id: u64,
    pub stack_id: u64,
}

#[vmux_api::ui_event(Eq)]
pub struct SideSheetStackCreateRequest {
    pub pane_id: u64,
}

#[vmux_api::ui_event(Eq)]
pub struct SideSheetProjectOpenRequest {
    pub pane_id: u64,
    pub path: String,
}

#[vmux_api::ui_event(Eq)]
pub struct SideSheetProjectPageOpenRequest {
    pub pane_id: u64,
    pub project: Option<vmux_project::ProjectId>,
}

#[vmux_api::ui_event(Eq)]
pub struct SideSheetSectionRequest {
    pub pane_id: u64,
    pub path: String,
    pub expanded: bool,
}

impl SideSheetSectionRequest {
    pub fn new(pane_id: u64, path: impl Into<String>, expanded: bool) -> Self {
        Self {
            pane_id,
            path: path.into(),
            expanded,
        }
    }
}

#[vmux_api::ui_event(Default, Eq)]
pub struct LayoutOverlayEvent {
    pub id: String,
    pub active: bool,
    pub kind: LayoutOverlayKind,
}

#[vmux_api::contract(Copy, Eq, Default)]
pub enum LayoutOverlayKind {
    #[default]
    Panel,
    Popover,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub struct LayoutOverlayDismissEffect {
    pub revision: u64,
}

#[vmux_api::contract(Copy, Eq)]
pub enum SplitDirection {
    Row,
    Column,
}

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum LayoutNode {
    Split {
        id: u64,
        direction: SplitDirection,
        children: Vec<LayoutNode>,
        flex_weights: Vec<f32>,
    },
    Pane {
        id: u64,
        is_active: bool,
        stacks: Vec<StackNode>,
    },
}
