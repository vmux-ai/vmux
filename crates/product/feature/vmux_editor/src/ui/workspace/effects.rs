use dioxus::prelude::*;
use vmux_api::editor::KeymapKind;
use vmux_contract::event::*;
use vmux_ui::directory::DirectoryKeys;
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::send;
use vmux_ui::platform::Platform;
use vmux_ui::scroll::ScrollIntoView;

use super::model::WorkspaceState;
use super::{Mode, NoteCursorActivation};
use crate::ui::dom::ScrolledLineHeight;
use crate::ui::explorer::{SEARCH_INPUT_ID, SidebarView};
use crate::ui::input::EditorFocus;
use crate::ui::note::NoteCursor;
use crate::ui::state::FileUi;

pub(super) fn use_workspace_effects(ws: WorkspaceState) {
    use_focus_effects(ws);
    use_cursor_effects(ws);
    use_view_mode_effects(ws);
    use_note_effects(ws);
    use_surface_effects(ws);
}

fn use_focus_effects(ws: WorkspaceState) {
    let ui = FileUi::current();
    let explorer_panel_effect = ui.use_field(|state| state.explorer.explorer_panel.as_ref());
    let mut explorer_search_focus_revision = ws.explorer_search_focus_revision;
    let mut find_revision = ws.cn.find_revision;
    let last_scroll_req = ws.vp.last_scroll_req;

    use_effect(move || {
        if (ws.doc.file_view_mode)() != FileViewMode::Editor {
            return;
        }
        let row = last_scroll_req();
        let layouts = ws.vp.line_layouts.read();
        if let Some(line) = layouts
            .iter()
            .find(|line| line.row <= row && row < line.row + u32::from(line.rows))
        {
            ws.outline_navigation.follow(line.line_no);
        }
    });

    use_effect(move || {
        explorer_panel_effect.for_each(|event| {
            if event.search && event.search_focus_revision > explorer_search_focus_revision() {
                explorer_search_focus_revision.set(event.search_focus_revision);
                spawn(async move {
                    Platform::sleep(0).await;
                    FocusClaim::new(SEARCH_INPUT_ID).request();
                });
            }
        })
    });

    let find_event = ui.use_field(|state| state.viewport.find.as_ref());
    use_effect(move || {
        find_event.for_each(|event| {
            if event.revision <= find_revision() {
                return;
            }
            find_revision.set(event.revision);
            if event.open {
                spawn(async move {
                    Platform::sleep(0).await;
                    EditorFocus::FIND.request();
                });
            }
        })
    });
}

fn use_cursor_effects(ws: WorkspaceState) {
    let ui = FileUi::current();
    let mut handled_document_revision = ws.doc.handled_revision;
    let mut last_scroll_req = ws.vp.last_scroll_req;
    let mut hover_diag = ws.lg.hover_diag;
    let mut note_dragging = ws.cn.note_dragging;
    let mut editor_dragging = ws.vp.editor_dragging;
    let mut editor_drag_origin = ws.vp.editor_drag_origin;
    let mut effect_cursor = ws.cn.effect_cursor;

    let file_meta = ui.use_field(|state| state.document.meta.as_ref());
    use_effect(move || {
        file_meta.for_each(|m| {
            let reset_view = *handled_document_revision.peek() != m.revision;
            handled_document_revision.set(m.revision);
            if !reset_view {
                return;
            }
            ws.vp.dom.reset();
            last_scroll_req.set(0);
            let _ = send(&FileScrollEvent {
                top_row: 0,
                needs_rows: ws.vp.viewport_state.peek().is_none(),
            });
            hover_diag.set(None);
            ws.cn.note_cursor.reset();
            note_dragging.set(false);
            editor_dragging.set(false);
            editor_drag_origin.set(None);
        })
    });

    let file_viewport = ui.use_field(|state| state.viewport.content.as_ref());
    use_effect(move || {
        file_viewport.for_each(|_| {
            let _ = send(&FileHoverDismissRequest);
        })
    });

    let file_cursor = ui.use_field(|state| state.viewport.cursor.as_ref());
    use_effect(move || {
        file_cursor.for_each(|c| {
            let moved = effect_cursor().ne(&c.primary);
            if moved {
                effect_cursor.set(c.primary);
            }
            let note_mode =
                *ws.doc.file_view_mode.peek() == FileViewMode::Note && *ws.doc.is_markdown.peek();
            if note_mode {
                let active = NoteCursor::block_index_for_line(
                    ws.cn.note_blocks.peek().as_slice(),
                    c.source_primary.line,
                );
                if *ws.cn.keymap.peek() == KeymapKind::Vim
                    && !ws.cn.note_cursor.editing()
                    && let Some(index) = active
                {
                    ws.cn.note_cursor.activate(index, c.source_primary.line);
                }
                if moved && let Some(index) = active {
                    ws.cn.note_cursor.reveal(index, c.source_primary.line);
                }
            }
            if moved && !note_mode {
                ws.vp.dom.reveal_caret();
            }
        })
    });
}

fn use_view_mode_effects(ws: WorkspaceState) {
    let ui = FileUi::current();
    let mut view_mode_revision = ws.doc.view_mode_revision;

    let scroll_by = ui.use_field(|state| state.viewport.scroll_by.as_ref());
    let mut scroll_effect_revision = use_signal(|| 0u64);
    use_effect(move || {
        scroll_by.for_each(|event| {
            if event.revision <= *scroll_effect_revision.peek() {
                return;
            }
            let Some(line_height) = ScrolledLineHeight {
                mode: (ws.doc.file_view_mode)(),
                kind: (ws.doc.document_kind)(),
                cell_height: (ws.vp.cell_dims)().height,
            }
            .resolve() else {
                return;
            };
            scroll_effect_revision.set(event.revision);
            ws.vp.dom.scroll_by(event.lines, line_height);
        })
    });

    let view_mode_event = ui.use_field(|state| state.document.view_mode.as_ref());
    use_effect(move || {
        view_mode_event.for_each(|event| {
            if event.revision <= *view_mode_revision.peek() {
                return;
            }
            view_mode_revision.set(event.revision);
            if (ws.doc.mode)() != Mode::Text {
                return;
            }
            if event.mode != FileViewMode::Note {
                ws.cn.note_cursor.set_editing(false);
            }
            match event.mode {
                FileViewMode::Note if (ws.doc.is_markdown)() => {
                    let line = (ws.cn.source_cursor)().line;
                    if let Some(index) =
                        NoteCursor::block_index_for_line(ws.cn.note_blocks.read().as_slice(), line)
                    {
                        ws.cn.note_cursor.activate_centered(index, line);
                    }
                    if ws.cn.note_cursor.editing() {
                        EditorFocus::FILE.request();
                    } else {
                        EditorFocus::CONTAINER.request();
                    }
                }
                FileViewMode::Editor => {
                    ws.vp
                        .dom
                        .center_row((ws.cn.cursor)().row, (ws.vp.cell_dims)().height);
                    EditorFocus::FILE.request();
                }
                FileViewMode::Note | FileViewMode::Form | FileViewMode::Diff => {
                    EditorFocus::CONTAINER.request()
                }
            }
        })
    });
}

fn use_note_effects(ws: WorkspaceState) {
    let ui = FileUi::current();

    let keymap_event = ui.use_field(|state| state.viewport.keymap.as_ref());
    use_effect(move || {
        keymap_event.for_each(|event| {
            if (ws.doc.mode)() != Mode::Text {
                return;
            }
            if event.keymap == KeymapKind::Vim
                && (ws.doc.file_view_mode)() == FileViewMode::Note
                && (ws.doc.is_markdown)()
            {
                let line = (ws.cn.source_cursor)().line;
                if let Some(index) =
                    NoteCursor::block_index_for_line(ws.cn.note_blocks.read().as_slice(), line)
                {
                    ws.cn.note_cursor.activate_centered(index, line);
                }
            }
            if (ws.doc.file_view_mode)() == FileViewMode::Note
                && (ws.doc.is_markdown)()
                && !ws.cn.note_cursor.editing()
            {
                EditorFocus::CONTAINER.request();
            } else {
                EditorFocus::FILE.request();
            }
        })
    });

    let note_event = ui.use_field(|state| state.document.note.as_ref());
    use_effect(move || {
        note_event.for_each(|event| {
            let FileNoteEvent {
                title: _,
                properties: _,
                properties_open: _,
                property_drafts: _,
                blocks,
                active: _,
                editing: _,
                edit_line: _,
                references: _,
                reveal_line,
            } = event;
            let activation = NoteCursorActivation::resolve(
                reveal_line,
                (ws.cn.keymap)() == KeymapKind::Vim
                    && (ws.doc.file_view_mode)() == FileViewMode::Note,
                (ws.cn.source_cursor)().line,
            );
            let activation = activation.and_then(|activation| {
                let line = match activation {
                    NoteCursorActivation::Center(line)
                    | NoteCursorActivation::PreserveViewport(line) => line,
                };
                NoteCursor::block_index_for_line(blocks.as_slice(), line)
                    .map(|index| (activation, index, line))
            });
            if let Some((activation, index, line)) = activation {
                match activation {
                    NoteCursorActivation::Center(_) => {
                        ws.cn.note_cursor.activate_centered(index, line)
                    }
                    NoteCursorActivation::PreserveViewport(_) => {
                        ws.cn.note_cursor.activate(index, line)
                    }
                }
            }
        })
    });
}

fn use_surface_effects(ws: WorkspaceState) {
    let ui = FileUi::current();
    let mut panel_focus_revision = ws.panel_focus_revision;
    let mut hover_diag = ws.lg.hover_diag;

    let panel_event = ui.use_field(|state| state.panel.panel.as_ref());
    use_effect(move || {
        panel_event.for_each(|state| {
            let focus = state.focus;
            if focus.revision <= panel_focus_revision() {
                return;
            }
            panel_focus_revision.set(focus.revision);
            spawn(async move {
                Platform::sleep(0).await;
                match focus.target {
                    FilePanelFocusTarget::None => {}
                    FilePanelFocusTarget::References => {
                        FocusClaim::new("refs-panel").request();
                    }
                    FilePanelFocusTarget::Editor => EditorFocus::FILE.request(),
                }
            });
        })
    });

    let directory_event = ui.use_field(|state| state.document.directory.as_ref());
    use_effect(move || {
        directory_event.for_each(|d| {
            hover_diag.set(None);
            if (ws.sidebar_view)() != SidebarView::Search {
                DirectoryKeys::focus();
            }
            let index = usize::try_from(d.selected).unwrap_or_default();
            ScrollIntoView::nearest(&format!("dir-row-{index}"));
        })
    });

    let media_event = ui.use_field(|state| state.document.media.as_ref());
    use_effect(move || {
        media_event.for_each(|_| {
            hover_diag.set(None);
        })
    });

    use_effect(move || {
        ws.vp.dom.announce(
            (ws.vp.cell_dims)(),
            (ws.vp.total_lines)(),
            ws.vp.last_resize,
        );
    });
}
