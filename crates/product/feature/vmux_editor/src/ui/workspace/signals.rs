use std::collections::HashMap;

use dioxus::prelude::*;
use vmux_api::editor::{CursorPos, EditMode, KeymapKind, SelSpan};
use vmux_ecs::event::*;
use vmux_git::event::{FileGitState, GitLineStatus};
use vmux_knowledge::KnowledgeProperty;

use crate::ui::note::NoteCursor;
use crate::ui::state::FileUi;

#[derive(Clone, Copy)]
pub(super) struct LanguageGitSignals {
    pub(super) diagnostics: Memo<Vec<FileDiagnostic>>,
    pub(super) hover_diag: Signal<Option<FileDiagnostic>>,
    pub(super) lsp_status: Memo<Option<FileLspStatus>>,
    pub(super) lsp_capabilities: Memo<Vec<EditorCapability>>,
    pub(super) lsp_install_notice: Memo<Option<LspInstallNotice>>,
    pub(super) code_actions: Memo<Option<FileCodeActions>>,
    pub(super) rename: Memo<Option<FileRenameState>>,
    pub(super) lsp_hover: Memo<Option<FileHoverState>>,
    pub(super) hover_pos: Signal<Option<(u32, u32)>>,
    pub(super) ctx_menu: Signal<Option<(f64, f64, u32, u32)>>,
    pub(super) git_state: Memo<FileGitState>,
    pub(super) git_repo_root: Memo<String>,
    pub(super) git_has_diff: Memo<bool>,
    pub(super) git_diff_viewport: Memo<Option<vmux_git::event::GitDiffViewport>>,
    pub(super) git_diff_rows: Memo<Vec<vmux_git::event::GitDiffRow>>,
    pub(super) git_line_markers: Memo<HashMap<u32, GitLineStatus>>,
}

impl LanguageGitSignals {
    pub(super) fn use_state(ui: FileUi, git_path: Memo<String>) -> Self {
        let diagnostics_state = ui.use_value(|state| state.language.diagnostics.as_ref());
        let diagnostics = use_memo(move || {
            let Some(state) = diagnostics_state.read().as_ref().cloned() else {
                return Vec::new();
            };
            if state.path == git_path() {
                state.diagnostics
            } else {
                Vec::new()
            }
        });
        let lsp_status_state = ui.use_value(|state| state.language.lsp_status.as_ref());
        let lsp_status = use_memo(move || {
            let state = lsp_status_state.read().as_ref().cloned()?;
            (state.path == git_path()).then_some(state)
        });
        let lsp_capabilities = use_memo(move || {
            lsp_status()
                .map(|state| state.capabilities)
                .unwrap_or_default()
        });
        let git_state_event = ui.use_value(|state| state.git.git_state.as_ref());
        let git_state = use_memo(move || git_state_event.read().clone().unwrap_or_default());
        let git_repo_root = use_memo(move || {
            let state = git_state();
            if state.path == git_path() {
                state.repo_root
            } else {
                String::new()
            }
        });
        let git_has_diff = use_memo(move || {
            let state = git_state();
            state.path == git_path() && state.has_diff
        });
        let git_diff_viewport = use_memo(move || {
            let state = git_state();
            (state.path == git_path())
                .then_some(state.diff_viewport)
                .flatten()
        });
        let git_diff_rows = use_memo(move || {
            let state = git_state();
            if state.path == git_path() {
                state.diff_rows
            } else {
                Vec::new()
            }
        });
        let git_line_markers = use_memo(move || {
            git_diff_viewport()
                .map(|viewport| {
                    viewport
                        .markers
                        .into_iter()
                        .map(|marker| (marker.line, marker.status))
                        .collect::<HashMap<_, _>>()
                })
                .unwrap_or_default()
        });
        Self {
            diagnostics,
            hover_diag: use_signal(|| Option::<FileDiagnostic>::None),
            lsp_status,
            lsp_capabilities,
            lsp_install_notice: ui.use_value(|state| Some(&state.language.lsp_install_notice)),
            code_actions: ui.use_value(|state| state.language.code_actions.as_ref()),
            rename: ui.use_value(|state| Some(&state.language.rename)),
            lsp_hover: ui.use_value(|state| Some(&state.language.hover)),
            hover_pos: use_signal(|| Option::<(u32, u32)>::None),
            ctx_menu: use_signal(|| Option::<(f64, f64, u32, u32)>::None),
            git_state,
            git_repo_root,
            git_has_diff,
            git_diff_viewport,
            git_diff_rows,
            git_line_markers,
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct CursorNoteSignals {
    pub(super) note_blocks: Memo<Vec<NoteBlock>>,
    pub(super) note_properties: Memo<Vec<KnowledgeProperty>>,
    pub(super) note_properties_open: Memo<bool>,
    pub(super) note_property_drafts: Memo<Vec<FilePropertyDraftState>>,
    pub(super) note_references: Memo<Vec<vmux_api::knowledge::KnowledgeReference>>,
    pub(super) note_cursor: NoteCursor,
    pub(super) note_dragging: Signal<bool>,
    pub(super) keymap: Memo<KeymapKind>,
    pub(super) cursor: Memo<CursorPos>,
    pub(super) carets: Memo<Vec<CursorPos>>,
    pub(super) sel: Memo<Vec<SelSpan>>,
    pub(super) source_cursor: Memo<CursorPos>,
    pub(super) source_sel: Memo<Vec<SelSpan>>,
    pub(super) ed_mode: Memo<EditMode>,
    pub(super) ed_label: Memo<String>,
    pub(super) search_spans: Memo<Vec<SelSpan>>,
    pub(super) word_spans: Memo<Vec<SelSpan>>,
    pub(super) find_total: Memo<u32>,
    pub(super) find_index: Memo<u32>,
    pub(super) find_open: Memo<bool>,
    pub(super) find_forward: Memo<bool>,
    pub(super) find_query: Memo<String>,
    pub(super) find_regex: Memo<bool>,
    pub(super) find_revision: Signal<u64>,
    pub(super) effect_cursor: Signal<CursorPos>,
}

impl CursorNoteSignals {
    pub(super) fn use_state(ui: FileUi) -> Self {
        let (
            note_blocks,
            note_properties,
            note_properties_open,
            note_property_drafts,
            note_references,
            note_cursor,
        ) = use_note_memos(ui);
        let find_state = ui.use_value(|state| state.viewport.find.as_ref());
        let find_open =
            use_memo(move || find_state.read().as_ref().is_some_and(|event| event.open));
        let find_forward =
            use_memo(move || find_state.read().as_ref().is_none_or(|event| event.forward));
        let find_query = use_memo(move || {
            find_state
                .read()
                .as_ref()
                .map(|event| event.query.clone())
                .unwrap_or_default()
        });
        let find_regex =
            use_memo(move || find_state.read().as_ref().is_some_and(|event| event.regex));
        let keymap_state = ui.use_value(|state| state.viewport.keymap.as_ref());
        let keymap = use_memo(move || {
            keymap_state
                .read()
                .as_ref()
                .map(|event| event.keymap)
                .unwrap_or_default()
        });
        let (cursor, carets, sel, source_cursor, source_sel) = use_cursor_positions(ui);
        let (ed_mode, ed_label, search_spans, word_spans, find_total, find_index) =
            use_cursor_overlays(ui);
        Self {
            note_blocks,
            note_properties,
            note_properties_open,
            note_property_drafts,
            note_references,
            note_cursor,
            note_dragging: use_signal(|| false),
            keymap,
            cursor,
            carets,
            sel,
            source_cursor,
            source_sel,
            ed_mode,
            ed_label,
            search_spans,
            word_spans,
            find_total,
            find_index,
            find_open,
            find_forward,
            find_query,
            find_regex,
            find_revision: use_signal(|| 0u64),
            effect_cursor: use_signal(CursorPos::default),
        }
    }
}

#[allow(clippy::type_complexity)]
fn use_note_memos(
    ui: FileUi,
) -> (
    Memo<Vec<NoteBlock>>,
    Memo<Vec<KnowledgeProperty>>,
    Memo<bool>,
    Memo<Vec<FilePropertyDraftState>>,
    Memo<Vec<vmux_api::knowledge::KnowledgeReference>>,
    NoteCursor,
) {
    let note_state = ui.use_value(|state| state.document.note.as_ref());
    let note_blocks = use_memo(move || {
        note_state
            .read()
            .as_ref()
            .map(|note| note.blocks.clone())
            .unwrap_or_default()
    });
    let note_properties = use_memo(move || {
        note_state
            .read()
            .as_ref()
            .map(|note| note.properties.clone())
            .unwrap_or_default()
    });
    let note_properties_open = use_memo(move || {
        note_state
            .read()
            .as_ref()
            .is_some_and(|note| note.properties_open)
    });
    let note_property_drafts = use_memo(move || {
        note_state
            .read()
            .as_ref()
            .map(|note| note.property_drafts.clone())
            .unwrap_or_default()
    });
    let note_references = use_memo(move || {
        note_state
            .read()
            .as_ref()
            .map(|note| note.references.clone())
            .unwrap_or_default()
    });
    let note_active = use_memo(move || note_state.read().as_ref().and_then(|note| note.active));
    let note_editing =
        use_memo(move || note_state.read().as_ref().is_some_and(|note| note.editing));
    let note_edit_line =
        use_memo(move || note_state.read().as_ref().and_then(|note| note.edit_line));
    let note_cursor = NoteCursor::new(note_active, note_editing, note_edit_line);
    (
        note_blocks,
        note_properties,
        note_properties_open,
        note_property_drafts,
        note_references,
        note_cursor,
    )
}

#[allow(clippy::type_complexity)]
fn use_cursor_positions(
    ui: FileUi,
) -> (
    Memo<CursorPos>,
    Memo<Vec<CursorPos>>,
    Memo<Vec<SelSpan>>,
    Memo<CursorPos>,
    Memo<Vec<SelSpan>>,
) {
    let cursor_state = ui.use_value(|state| state.viewport.cursor.as_ref());
    let cursor = use_memo(move || {
        cursor_state
            .read()
            .as_ref()
            .map(|state| state.primary)
            .unwrap_or_default()
    });
    let carets = use_memo(move || {
        cursor_state
            .read()
            .as_ref()
            .map(|state| state.carets.clone())
            .unwrap_or_default()
    });
    let sel = use_memo(move || {
        cursor_state
            .read()
            .as_ref()
            .map(|state| state.selections.clone())
            .unwrap_or_default()
    });
    let source_cursor = use_memo(move || {
        cursor_state
            .read()
            .as_ref()
            .map(|state| state.source_primary)
            .unwrap_or_default()
    });
    let source_sel = use_memo(move || {
        cursor_state
            .read()
            .as_ref()
            .map(|state| state.source_selections.clone())
            .unwrap_or_default()
    });
    (cursor, carets, sel, source_cursor, source_sel)
}

#[allow(clippy::type_complexity)]
fn use_cursor_overlays(
    ui: FileUi,
) -> (
    Memo<EditMode>,
    Memo<String>,
    Memo<Vec<SelSpan>>,
    Memo<Vec<SelSpan>>,
    Memo<u32>,
    Memo<u32>,
) {
    let cursor_state = ui.use_value(|state| state.viewport.cursor.as_ref());
    let ed_mode = use_memo(move || {
        cursor_state
            .read()
            .as_ref()
            .map(|state| state.mode)
            .unwrap_or(EditMode::Insert)
    });
    let ed_label = use_memo(move || {
        cursor_state
            .read()
            .as_ref()
            .map(|state| state.mode_label.clone())
            .unwrap_or_default()
    });
    let search_spans = use_memo(move || {
        cursor_state
            .read()
            .as_ref()
            .map(|state| state.search.clone())
            .unwrap_or_default()
    });
    let word_spans = use_memo(move || {
        cursor_state
            .read()
            .as_ref()
            .map(|state| state.word_highlights.clone())
            .unwrap_or_default()
    });
    let find_total = use_memo(move || {
        cursor_state
            .read()
            .as_ref()
            .map(|state| state.search_total)
            .unwrap_or_default()
    });
    let find_index = use_memo(move || {
        cursor_state
            .read()
            .as_ref()
            .map(|state| state.search_index)
            .unwrap_or_default()
    });
    (
        ed_mode,
        ed_label,
        search_spans,
        word_spans,
        find_total,
        find_index,
    )
}
