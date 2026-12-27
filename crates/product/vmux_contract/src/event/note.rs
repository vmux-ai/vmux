use vmux_api::knowledge::{KnowledgeProperty, KnowledgePropertyKind, KnowledgeReference};

use super::FileLine;

#[vmux_api::contract(Copy)]
pub enum NoteTableAlign {
    None,
    Left,
    Center,
    Right,
}

#[vmux_api::contract]
pub struct NoteLinkTarget {
    pub target: String,
    pub path: String,
    pub line: Option<u32>,
    pub exists: bool,
    pub embed: bool,
}

#[vmux_api::contract(recursive)]
pub enum NoteInline {
    Text(String),
    Code(String),
    Strong(Vec<NoteInline>),
    Emph(Vec<NoteInline>),
    Strike(Vec<NoteInline>),
    Link {
        href: String,
        inlines: Vec<NoteInline>,
        knowledge: Option<NoteLinkTarget>,
    },
    Image {
        src: String,
        alt: String,
    },
    SoftBreak,
    HardBreak,
}

#[vmux_api::contract(recursive)]
pub struct NoteListItem {
    pub source_line: u32,
    pub task: Option<bool>,
    pub blocks: Vec<NoteBlockKind>,
}

#[vmux_api::contract(recursive)]
pub enum NoteBlockKind {
    Heading {
        level: u8,
        inlines: Vec<NoteInline>,
    },
    Paragraph {
        inlines: Vec<NoteInline>,
    },
    List {
        ordered: bool,
        start: u64,
        items: Vec<NoteListItem>,
    },
    CodeBlock {
        lang: String,
        lines: Vec<FileLine>,
    },
    BlockQuote {
        blocks: Vec<NoteBlockKind>,
    },
    Table {
        aligns: Vec<NoteTableAlign>,
        header: Vec<Vec<NoteInline>>,
        rows: Vec<Vec<Vec<NoteInline>>>,
    },
    ThematicBreak,
    Html {
        raw: String,
    },
}

#[vmux_api::contract]
pub struct NoteBlock {
    pub start_line: u32,
    pub end_line: u32,
    pub source: String,
    pub block: NoteBlockKind,
}

#[vmux_api::contract]
pub struct FileNoteEvent {
    pub title: String,
    pub properties: Vec<KnowledgeProperty>,
    pub properties_open: bool,
    pub property_drafts: Vec<FilePropertyDraftState>,
    pub blocks: Vec<NoteBlock>,
    pub active: Option<u32>,
    pub editing: bool,
    pub edit_line: Option<u32>,
    pub references: Vec<KnowledgeReference>,
    pub reveal_line: Option<u32>,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct FileNoteEditRequest;

#[vmux_api::ui_event(Copy, Eq)]
pub struct FileNoteEditDismissRequest;

#[vmux_api::ui_event(Eq)]
pub struct FilePropertyEdit {
    pub original_key: String,
    pub key: String,
    pub kind: KnowledgePropertyKind,
    pub values: Vec<String>,
    pub remove: bool,
}

#[vmux_api::contract(Default, Eq)]
pub struct FilePropertyDraftState {
    pub original_key: String,
    pub key: String,
    pub scalar: String,
    pub item: String,
}

#[vmux_api::ui_event(Default, Eq)]
pub struct FilePropertyDraftRequest {
    pub draft: FilePropertyDraftState,
}

#[vmux_api::ui_event(Copy, Eq)]
pub struct FileNotePropertiesToggleRequest;

#[vmux_api::ui_event(Eq)]
pub struct KnowledgeLinkOpen {
    pub path: String,
    pub title: String,
    pub line: Option<u32>,
    pub create: bool,
}
