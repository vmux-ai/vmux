#[vmux_api::contract(Default, Eq)]
pub struct KnowledgeReference {
    pub title: String,
    pub path: String,
    pub line: u32,
    pub preview: String,
    pub unlinked: bool,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum KnowledgePropertyKind {
    #[default]
    Text,
    Number,
    Checkbox,
    Date,
    List,
    Link,
    Tags,
}

#[vmux_api::contract(Default, Eq)]
pub struct KnowledgeProperty {
    pub key: String,
    pub kind: KnowledgePropertyKind,
    pub values: Vec<String>,
}

#[vmux_api::contract(Default, Eq)]
pub struct KnowledgeKanbanCard {
    pub path: String,
    pub title: String,
    pub status: String,
    pub subtitle: String,
    pub tags: Vec<String>,
    pub updated: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct KnowledgeKanbanColumn {
    pub status: String,
    pub cards: Vec<KnowledgeKanbanCard>,
}

#[vmux_api::contract(Default, Eq)]
pub struct KnowledgeKanbanState {
    pub folder: String,
    pub available: bool,
    pub board_mode: bool,
    pub columns: Vec<KnowledgeKanbanColumn>,
}

#[vmux_api::ui_event(Eq)]
pub struct KnowledgeKanbanMoveRequest {
    pub path: String,
    pub status: String,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct KnowledgeBoardToggleRequest {
    pub board_mode: bool,
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum MarkdownRevisionRowKind {
    #[default]
    Context,
    Added,
    Removed,
    Modified,
}

#[vmux_api::contract(Default, Eq)]
pub struct MarkdownRevisionRow {
    pub kind: MarkdownRevisionRowKind,
    pub left_line: Option<u32>,
    pub left_text: String,
    pub right_line: Option<u32>,
    pub right_text: String,
}

#[vmux_api::contract(Default, Eq)]
pub struct MarkdownRevisionDiffState {
    pub path: String,
    pub baseline_label: String,
    pub current_label: String,
    pub has_changes: bool,
    pub added: u32,
    pub removed: u32,
    pub rows: Vec<MarkdownRevisionRow>,
}
