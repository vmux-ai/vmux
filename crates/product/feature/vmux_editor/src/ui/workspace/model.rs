use std::collections::HashMap;

use dioxus::prelude::*;
use vmux_ecs::event::*;
use vmux_setting::EXPLORER_DEFAULT_WIDTH;
use vmux_ui::ime::{ImeGuard, use_ime_guard};

use super::Mode;
use super::signals::{CursorNoteSignals, LanguageGitSignals};
use crate::ui::dom::EditorDom;
use crate::ui::explorer::SidebarView;
use crate::ui::key::{FileKeys, use_file_keys};
use crate::ui::outline_navigation::OutlineNavigation;
use crate::ui::sidebar::ExplorerPane;
use crate::ui::state::FileUi;
use crate::ui::text_geometry::CellMetrics;

#[derive(Clone, Copy)]
pub(super) struct DocumentSignals {
    pub(super) handled_revision: Signal<u64>,
    pub(super) read_only: Memo<bool>,
    pub(super) path: Memo<String>,
    pub(super) git_path: Memo<String>,
    pub(super) mode: Memo<Mode>,
    pub(super) media: Memo<Option<FileMediaEvent>>,
    pub(super) dir_entries: Memo<Vec<FileDirEntry>>,
    pub(super) parent_entries: Memo<Vec<FileDirEntry>>,
    pub(super) selected: Memo<usize>,
    pub(super) error: Memo<String>,
    pub(super) error_undecodable: Memo<bool>,
    pub(super) doc_title: Memo<String>,
    pub(super) document_kind: Memo<FileDocumentKind>,
    pub(super) language: Memo<String>,
    pub(super) indent: Memo<FileIndent>,
    pub(super) line_ending: Memo<FileLineEnding>,
    pub(super) encoding: Memo<FileEncoding>,
    pub(super) preview: Memo<Option<FilePreviewItem>>,
    pub(super) thumbs: Memo<HashMap<String, String>>,
    pub(super) theme_style: Memo<String>,
    pub(super) file_view_mode: Memo<FileViewMode>,
    pub(super) view_mode_revision: Signal<u64>,
    pub(super) is_markdown: Memo<bool>,
    pub(super) config: Memo<Option<FileConfigEvent>>,
    pub(super) reading_note: Memo<bool>,
    pub(super) edit_notice: Memo<Option<FileEditNotice>>,
    pub(super) kanban: Memo<Option<vmux_api::knowledge::KnowledgeKanbanState>>,
    pub(super) markdown_diff: Memo<Option<vmux_api::knowledge::MarkdownRevisionDiffState>>,
}

impl DocumentSignals {
    pub(super) fn use_state(ui: FileUi) -> Self {
        let handled_revision = use_signal(|| 0u64);
        let meta_state = ui.use_value(|state| state.document.meta.as_ref());
        let checkout_state = ui.use_value(|state| state.document.checkout.as_ref());
        let read_only =
            use_memo(move || checkout_state.read().as_ref().is_some_and(|s| s.read_only));
        let (path, git_path, mode, media, dir_entries, parent_entries, selected, doc_title) =
            use_document_identity(ui, meta_state);
        let error_state = ui.use_value(|state| state.document.error.as_ref());
        let error = use_memo(move || {
            error_state
                .read()
                .as_ref()
                .map(|e| e.message.clone())
                .unwrap_or_default()
        });
        let error_undecodable =
            use_memo(move || error_state.read().as_ref().is_some_and(|e| e.undecodable));
        let (document_kind, language, indent, line_ending, encoding) =
            use_document_format(ui, meta_state);
        let (preview, thumbs, theme_style, file_view_mode, view_mode_revision, edit_notice) =
            use_document_presentation(ui);
        let is_markdown = use_memo(move || document_kind() == FileDocumentKind::Markdown);
        let config = ui.use_value(|state| state.document.config.as_ref());
        let reading_note =
            use_memo(move || file_view_mode() == FileViewMode::Note && is_markdown());
        let kanban = ui.use_value(|state| state.document.kanban.as_ref());
        let markdown_diff = ui.use_value(|state| state.document.markdown_diff.as_ref());
        Self {
            handled_revision,
            read_only,
            path,
            git_path,
            mode,
            media,
            dir_entries,
            parent_entries,
            selected,
            error,
            error_undecodable,
            doc_title,
            document_kind,
            language,
            indent,
            line_ending,
            encoding,
            preview,
            thumbs,
            theme_style,
            file_view_mode,
            view_mode_revision,
            is_markdown,
            config,
            reading_note,
            edit_notice,
            kanban,
            markdown_diff,
        }
    }
}

#[allow(clippy::type_complexity)]
fn use_document_identity(
    ui: FileUi,
    meta_state: Memo<Option<FileMetaEvent>>,
) -> (
    Memo<String>,
    Memo<String>,
    Memo<Mode>,
    Memo<Option<FileMediaEvent>>,
    Memo<Vec<FileDirEntry>>,
    Memo<Vec<FileDirEntry>>,
    Memo<usize>,
    Memo<String>,
) {
    let directory_state = ui.use_value(|state| state.document.directory.as_ref());
    let media_state = ui.use_value(|state| state.document.media.as_ref());
    let note_state = ui.use_value(|state| state.document.note.as_ref());
    let path = use_memo(move || {
        directory_state
            .read()
            .as_ref()
            .map(|d| d.path.clone())
            .or_else(|| meta_state.read().as_ref().map(|m| m.path.clone()))
            .unwrap_or_default()
    });
    let git_path = use_memo(move || {
        directory_state
            .read()
            .as_ref()
            .map(|d| d.abs_path.clone())
            .or_else(|| meta_state.read().as_ref().map(|m| m.abs_path.clone()))
            .unwrap_or_default()
    });
    let mode = use_memo(move || {
        media_state
            .read()
            .as_ref()
            .map(|media| Mode::Media(media.kind))
            .unwrap_or_else(|| {
                if directory_state.read().is_some() {
                    Mode::Dir
                } else {
                    Mode::Text
                }
            })
    });
    let media = use_memo(move || media_state.read().as_ref().cloned());
    let dir_entries = use_memo(move || {
        directory_state
            .read()
            .as_ref()
            .map(|directory| directory.entries.clone())
            .unwrap_or_default()
    });
    let parent_entries = use_memo(move || {
        directory_state
            .read()
            .as_ref()
            .map(|directory| directory.parent_entries.clone())
            .unwrap_or_default()
    });
    let selected = use_memo(move || {
        directory_state
            .read()
            .as_ref()
            .map(|directory| usize::try_from(directory.selected).unwrap_or_default())
            .unwrap_or_default()
    });
    let doc_title = use_memo(move || {
        if let Some(directory) = directory_state.read().as_ref() {
            return directory.path.clone();
        }
        if let Some(note) = note_state.read().as_ref()
            && !note.title.is_empty()
        {
            return note.title.clone();
        }
        let path = path();
        path.rsplit('/').next().unwrap_or(&path).to_string()
    });
    (
        path,
        git_path,
        mode,
        media,
        dir_entries,
        parent_entries,
        selected,
        doc_title,
    )
}

#[allow(clippy::type_complexity)]
fn use_document_format(
    ui: FileUi,
    meta_state: Memo<Option<FileMetaEvent>>,
) -> (
    Memo<FileDocumentKind>,
    Memo<String>,
    Memo<FileIndent>,
    Memo<FileLineEnding>,
    Memo<FileEncoding>,
) {
    let shape_state = ui.use_value(|state| state.document.shape.as_ref());
    let encoding_state = ui.use_value(|state| state.document.encoding.as_ref());
    let document_kind = use_memo(move || {
        meta_state
            .read()
            .as_ref()
            .map(|meta| meta.kind)
            .unwrap_or_default()
    });
    let language = use_memo(move || {
        meta_state
            .read()
            .as_ref()
            .map(|meta| meta.language.clone())
            .unwrap_or_default()
    });
    let indent = use_memo(move || {
        shape_state
            .read()
            .as_ref()
            .map(|shape| shape.indent)
            .or_else(|| meta_state.read().as_ref().map(|meta| meta.indent))
            .unwrap_or_default()
    });
    let line_ending = use_memo(move || {
        shape_state
            .read()
            .as_ref()
            .map(|shape| shape.line_ending)
            .or_else(|| meta_state.read().as_ref().map(|meta| meta.line_ending))
            .unwrap_or_default()
    });
    let encoding = use_memo(move || {
        encoding_state
            .read()
            .as_ref()
            .map(|state| state.encoding)
            .or_else(|| meta_state.read().as_ref().map(|meta| meta.encoding))
            .unwrap_or_default()
    });
    (document_kind, language, indent, line_ending, encoding)
}

#[allow(clippy::type_complexity)]
fn use_document_presentation(
    ui: FileUi,
) -> (
    Memo<Option<FilePreviewItem>>,
    Memo<HashMap<String, String>>,
    Memo<String>,
    Memo<FileViewMode>,
    Signal<u64>,
    Memo<Option<FileEditNotice>>,
) {
    let edit_notice = ui.use_value(|state| Some(&state.document.edit_notice));
    let preview_state = ui.use_value(|state| state.document.preview.as_ref());
    let preview = use_memo(move || {
        preview_state
            .read()
            .as_ref()
            .and_then(|state| state.selected.clone())
    });
    let thumbs = use_memo(move || {
        preview_state
            .read()
            .as_ref()
            .map(|state| {
                state
                    .thumbnails
                    .iter()
                    .map(|thumbnail| (thumbnail.path.clone(), thumbnail.url.clone()))
                    .collect::<HashMap<_, _>>()
            })
            .unwrap_or_default()
    });
    let theme = ui.use_value(|state| state.document.theme.as_ref());
    let theme_style = use_memo(move || {
        let Some(theme) = theme.read().as_ref().cloned() else {
            return String::new();
        };
        let mut style = String::new();
        if !theme.font_family.is_empty() {
            let escaped = super::theme::ThemeStyle(&theme.font_family).escape_css_string();
            if !escaped.is_empty() {
                style.push_str(&format!("font-family:\"{escaped}\",var(--font-mono);"));
            }
        }
        if theme.font_size > 0.0 {
            style.push_str(&format!("font-size:{}px;", theme.font_size));
        }
        if theme.line_height > 0.0 {
            style.push_str(&format!("line-height:{};", theme.line_height));
        }
        style
    });
    let view_mode = ui.use_value(|state| state.document.view_mode.as_ref());
    let file_view_mode = use_memo(move || {
        view_mode
            .read()
            .as_ref()
            .map(|event| event.mode)
            .unwrap_or(FileViewMode::Note)
    });
    let view_mode_revision = use_signal(|| 0u64);
    (
        preview,
        thumbs,
        theme_style,
        file_view_mode,
        view_mode_revision,
        edit_notice,
    )
}

#[derive(Clone, Copy)]
pub(super) struct ViewportSignals {
    pub(super) viewport_state: Memo<Option<FileViewportPatch>>,
    pub(super) total_lines: Memo<u32>,
    pub(super) total_rows: Memo<u32>,
    pub(super) first_row: Memo<u32>,
    pub(super) gutter_hover: Signal<bool>,
    pub(super) lines: Memo<Vec<FileLine>>,
    pub(super) sticky_lines: Memo<Vec<FileLine>>,
    pub(super) line_layouts: Memo<Vec<FileLineLayout>>,
    pub(super) wrap_columns: Memo<u16>,
    pub(super) cell_dims: Signal<CellMetrics>,
    pub(super) dom: EditorDom,
    pub(super) last_resize: Signal<FileResizeEvent>,
    pub(super) last_scroll_req: Signal<u32>,
    pub(super) editor_dragging: Signal<bool>,
    pub(super) editor_drag_origin: Signal<Option<(i32, i32)>>,
}

impl ViewportSignals {
    pub(super) fn use_state(ui: FileUi) -> Self {
        let meta_state = ui.use_value(|state| state.document.meta.as_ref());
        let viewport_state = ui.use_value(|state| state.viewport.content.as_ref());
        let total_lines = use_memo(move || {
            viewport_state
                .read()
                .as_ref()
                .map(|viewport| viewport.total_lines)
                .or_else(|| meta_state.read().as_ref().map(|meta| meta.total_lines))
                .unwrap_or_default()
        });
        let total_rows = use_memo(move || {
            viewport_state
                .read()
                .as_ref()
                .map(|viewport| viewport.total_rows)
                .unwrap_or_default()
        });
        let first_row = use_memo(move || {
            viewport_state
                .read()
                .as_ref()
                .map(|viewport| viewport.first_row)
                .unwrap_or_default()
        });
        let lines = use_memo(move || {
            viewport_state
                .read()
                .as_ref()
                .map(|viewport| viewport.lines.clone())
                .unwrap_or_default()
        });
        let sticky_lines = use_memo(move || {
            viewport_state
                .read()
                .as_ref()
                .map(|viewport| viewport.sticky.clone())
                .unwrap_or_default()
        });
        let line_layouts = use_memo(move || {
            viewport_state
                .read()
                .as_ref()
                .map(|viewport| viewport.layouts.clone())
                .unwrap_or_default()
        });
        let wrap_columns = use_memo(move || {
            viewport_state
                .read()
                .as_ref()
                .map(|viewport| viewport.wrap_columns)
                .unwrap_or_default()
        });
        Self {
            viewport_state,
            total_lines,
            total_rows,
            first_row,
            gutter_hover: use_signal(|| false),
            lines,
            sticky_lines,
            line_layouts,
            wrap_columns,
            cell_dims: use_signal(CellMetrics::default),
            dom: EditorDom::new(),
            last_resize: use_signal(FileResizeEvent::default),
            last_scroll_req: use_signal(|| 0u32),
            editor_dragging: use_signal(|| false),
            editor_drag_origin: use_signal(|| Option::<(i32, i32)>::None),
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct WorkspaceState {
    pub(super) doc: DocumentSignals,
    pub(super) vp: ViewportSignals,
    pub(super) lg: LanguageGitSignals,
    pub(super) cn: CursorNoteSignals,
    pub(super) sidebar_view: Memo<SidebarView>,
    pub(super) explorer: ExplorerPane,
    pub(super) explorer_search_focus_revision: Signal<u64>,
    pub(super) open_editors: Memo<Option<OpenEditorsEvent>>,
    pub(super) tidy: Memo<Option<FileTidyState>>,
    pub(super) panel: Memo<FilePanelState>,
    pub(super) panel_focus_revision: Signal<u64>,
    pub(super) ime: ImeGuard,
    pub(super) typed: Signal<String>,
    pub(super) outline_navigation: OutlineNavigation,
    pub(super) keys: FileKeys,
}

impl WorkspaceState {
    pub(super) fn use_state(ui: FileUi) -> Self {
        let doc = DocumentSignals::use_state(ui);
        let vp = ViewportSignals::use_state(ui);
        let lg = LanguageGitSignals::use_state(ui, doc.git_path);
        let cn = CursorNoteSignals::use_state(ui);
        let explorer_panel = ui.use_value(|state| state.explorer.explorer_panel.as_ref());
        let mode = doc.mode;
        let explorer_visible = use_memo(move || {
            let panel = explorer_panel.read();
            let Some(panel) = panel.as_ref() else {
                return false;
            };
            panel.visible && (mode() != Mode::Dir || panel.search)
        });
        let explorer_width = use_memo(move || {
            explorer_panel
                .read()
                .as_ref()
                .map(|panel| panel.width)
                .unwrap_or(EXPLORER_DEFAULT_WIDTH)
        });
        let sidebar_view = use_memo(move || {
            if explorer_panel
                .read()
                .as_ref()
                .is_some_and(|panel| panel.search)
            {
                SidebarView::Search
            } else {
                SidebarView::Explorer
            }
        });
        let panel_state = ui.use_value(|state| state.panel.panel.as_ref());
        let panel = use_memo(move || panel_state.read().as_ref().cloned().unwrap_or_default());
        let outline = ui.use_value(|state| state.explorer.outline.as_ref());
        let outline_rows = use_memo(move || {
            outline
                .read()
                .as_ref()
                .map(|event| event.items.clone())
                .unwrap_or_default()
        });
        let outline_navigation = OutlineNavigation::use_state(
            doc.reading_note,
            cn.note_blocks,
            outline_rows,
            doc.git_path,
        );
        let keys = use_file_keys(panel.into());
        use_context_provider(|| keys);
        Self {
            doc,
            vp,
            lg,
            cn,
            sidebar_view,
            explorer: ExplorerPane::new(explorer_visible, explorer_width),
            explorer_search_focus_revision: use_signal(|| 0u64),
            open_editors: ui.use_value(|state| state.explorer.open_editors.as_ref()),
            tidy: ui.use_value(|state| Some(&state.explorer.tidy)),
            panel,
            panel_focus_revision: use_signal(|| 0u64),
            ime: use_ime_guard(),
            typed: use_signal(String::new),
            outline_navigation,
            keys,
        }
    }
}
