use dioxus::prelude::*;
use vmux_api::editor::KeymapKind;
use vmux_contract::event::*;
use vmux_ui::directory::DirectoryKeys;
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::send;
use vmux_ui::platform::Platform;
use vmux_ui::transport::HostEffect;

use super::model::WorkspaceState;
use super::{Mode, NoteCursorActivation};
use crate::ui::SCROLL_ID;
use crate::ui::dom::{CenterRow, ScrolledLineHeight};
use crate::ui::explorer::{SEARCH_INPUT_ID, SidebarView};
use crate::ui::input::EditorFocus;
use crate::ui::note::{NoteActivate, NoteBlockIndex, NoteReveal};
use crate::ui::outline_navigation::OutlineFollow;
use crate::ui::state::{FileUi, use_file_ui_field};
use crate::ui::text_geometry::GutterWidth;

pub(super) fn use_workspace_effects(ws: WorkspaceState) {
    use_focus_effects(ws);
    use_cursor_effects(ws);
    use_view_mode_effects(ws);
    use_note_effects(ws);
    use_surface_effects(ws);
}

fn use_focus_effects(ws: WorkspaceState) {
    let ui = FileUi::from(());
    let mut explorer_panel_effect =
        use_file_ui_field(ui, |state| state.explorer.explorer_panel.as_ref());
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
            let () = From::from(OutlineFollow(ws.outline_navigation, line.line_no));
        }
    });

    use_effect(move || {
        if let Some(event) = explorer_panel_effect.next()
            && event.search
            && event.search_focus_revision > explorer_search_focus_revision()
        {
            explorer_search_focus_revision.set(event.search_focus_revision);
            spawn(async move {
                Platform::Sleep(0).await;
                () = <()>::from(FocusClaim::from(SEARCH_INPUT_ID));
            });
        }
    });

    let mut find_event = use_file_ui_field(ui, |state| state.viewport.find.as_ref());
    use_effect(move || {
        if let Some(event) = find_event.next() {
            if event.revision <= find_revision() {
                return;
            }
            find_revision.set(event.revision);
            if event.open {
                spawn(async move {
                    Platform::Sleep(0).await;
                    () = <()>::from(FocusClaim::from(EditorFocus::FIND));
                });
            }
        }
    });
}

fn use_cursor_effects(ws: WorkspaceState) {
    let ui = FileUi::from(());
    let mut handled_document_revision = ws.doc.handled_revision;
    let mut last_scroll_req = ws.vp.last_scroll_req;
    let mut hover_diag = ws.lg.hover_diag;
    let mut note_dragging = ws.cn.note_dragging;
    let mut editor_dragging = ws.vp.editor_dragging;
    let mut editor_drag_origin = ws.vp.editor_drag_origin;
    let mut effect_cursor = ws.cn.effect_cursor;

    let mut file_meta = use_file_ui_field(ui, |state| state.document.meta.as_ref());
    use_effect(move || {
        if let Some(m) = file_meta.next() {
            let reset_view = *handled_document_revision.peek() != m.revision;
            handled_document_revision.set(m.revision);
            if !reset_view {
                return;
            }
            let _ = bool::from(HostEffect::ScrollTo {
                element: SCROLL_ID.into(),
                top: 0.0,
            });
            last_scroll_req.set(0);
            let _ = send(&FileScrollEvent {
                top_row: 0,
                needs_rows: ws.vp.viewport_state.peek().is_none(),
            });
            hover_diag.set(None);
            let _ = send(&FileNoteEditDismissRequest);
            note_dragging.set(false);
            editor_dragging.set(false);
            editor_drag_origin.set(None);
        }
    });

    let mut file_viewport = use_file_ui_field(ui, |state| state.viewport.content.as_ref());
    use_effect(move || {
        if file_viewport.next().is_some() {
            let _ = send(&FileHoverDismissRequest);
        }
    });

    let mut file_cursor = use_file_ui_field(ui, |state| state.viewport.cursor.as_ref());
    use_effect(move || {
        if let Some(c) = file_cursor.next() {
            let moved = effect_cursor().ne(&c.primary);
            if moved {
                effect_cursor.set(c.primary);
            }
            let note_mode =
                *ws.doc.file_view_mode.peek() == FileViewMode::Note && *ws.doc.is_markdown.peek();
            if note_mode {
                let active = NoteBlockIndex::from((
                    ws.cn.note_blocks.peek().as_slice(),
                    c.source_primary.line,
                ))
                .0;
                if *ws.cn.keymap.peek() == KeymapKind::Vim
                    && !(ws.cn.note_cursor.editing)()
                    && let Some(index) = active
                {
                    let () = From::from(NoteActivate {
                        block_index: index,
                        line: c.source_primary.line,
                        center: false,
                    });
                }
                if moved && let Some(index) = active {
                    let () = From::from(NoteReveal {
                        block_index: index,
                        line: c.source_primary.line,
                    });
                }
            }
            if moved && !note_mode {
                let _ = bool::from(HostEffect::ScrollIntoView {
                    element: EditorFocus::FILE_INPUT_ID.into(),
                });
            }
        }
    });
}

fn use_view_mode_effects(ws: WorkspaceState) {
    let ui = FileUi::from(());
    let mut view_mode_revision = ws.doc.view_mode_revision;

    let mut scroll_by = use_file_ui_field(ui, |state| state.viewport.scroll_by.as_ref());
    let mut scroll_effect_revision = use_signal(|| 0u64);
    use_effect(move || {
        if let Some(event) = scroll_by.next() {
            if event.revision <= *scroll_effect_revision.peek() {
                return;
            }
            let Some(line_height) = Option::<f64>::from(ScrolledLineHeight {
                mode: (ws.doc.file_view_mode)(),
                kind: (ws.doc.document_kind)(),
                cell_height: (ws.vp.cell_dims)().height,
            }) else {
                return;
            };
            scroll_effect_revision.set(event.revision);
            let from = ws.vp.dom.offset.peek().1;
            let _ = bool::from(HostEffect::ScrollTo {
                element: SCROLL_ID.into(),
                top: (from + event.lines as f64 * line_height).max(0.0),
            });
        }
    });

    let mut view_mode_event = use_file_ui_field(ui, |state| state.document.view_mode.as_ref());
    use_effect(move || {
        if let Some(event) = view_mode_event.next() {
            if event.revision <= *view_mode_revision.peek() {
                return;
            }
            view_mode_revision.set(event.revision);
            if (ws.doc.mode)() != Mode::Text {
                return;
            }
            if event.mode != FileViewMode::Note {
                let _ = send(&FileNoteEditDismissRequest);
            }
            match event.mode {
                FileViewMode::Note if (ws.doc.is_markdown)() => {
                    let line = (ws.cn.source_cursor)().line;
                    if let Some(index) =
                        NoteBlockIndex::from((ws.cn.note_blocks.read().as_slice(), line)).0
                    {
                        let () = From::from(NoteActivate {
                            block_index: index,
                            line,
                            center: true,
                        });
                    }
                    if (ws.cn.note_cursor.editing)() {
                        () = <()>::from(FocusClaim::from(EditorFocus::FILE));
                    } else {
                        () = <()>::from(FocusClaim::from(EditorFocus::CONTAINER));
                    }
                }
                FileViewMode::Editor => {
                    let () = From::from(CenterRow {
                        dom: ws.vp.dom,
                        row: (ws.cn.cursor)().row,
                        char_height: (ws.vp.cell_dims)().height,
                    });
                    () = <()>::from(FocusClaim::from(EditorFocus::FILE));
                }
                FileViewMode::Note | FileViewMode::Form | FileViewMode::Diff => {
                    <()>::from(FocusClaim::from(EditorFocus::CONTAINER))
                }
            }
        }
    });
}

fn use_note_effects(ws: WorkspaceState) {
    let ui = FileUi::from(());

    let mut keymap_event = use_file_ui_field(ui, |state| state.viewport.keymap.as_ref());
    use_effect(move || {
        if let Some(event) = keymap_event.next() {
            if (ws.doc.mode)() != Mode::Text {
                return;
            }
            if event.keymap == KeymapKind::Vim
                && (ws.doc.file_view_mode)() == FileViewMode::Note
                && (ws.doc.is_markdown)()
            {
                let line = (ws.cn.source_cursor)().line;
                if let Some(index) =
                    NoteBlockIndex::from((ws.cn.note_blocks.read().as_slice(), line)).0
                {
                    let () = From::from(NoteActivate {
                        block_index: index,
                        line,
                        center: true,
                    });
                }
            }
            if (ws.doc.file_view_mode)() == FileViewMode::Note
                && (ws.doc.is_markdown)()
                && !(ws.cn.note_cursor.editing)()
            {
                () = <()>::from(FocusClaim::from(EditorFocus::CONTAINER));
            } else {
                () = <()>::from(FocusClaim::from(EditorFocus::FILE));
            }
        }
    });

    let mut note_event = use_file_ui_field(ui, |state| state.document.note.as_ref());
    use_effect(move || {
        if let Some(event) = note_event.next() {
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
            let activation = NoteCursorActivation::try_from((
                reveal_line,
                (ws.cn.keymap)() == KeymapKind::Vim
                    && (ws.doc.file_view_mode)() == FileViewMode::Note,
                (ws.cn.source_cursor)().line,
            ))
            .ok();
            let activation = activation.and_then(|activation| {
                let line = match activation {
                    NoteCursorActivation::Center(line)
                    | NoteCursorActivation::PreserveViewport(line) => line,
                };
                NoteBlockIndex::from((blocks.as_slice(), line))
                    .0
                    .map(|index| (activation, index, line))
            });
            if let Some((activation, index, line)) = activation {
                let () = From::from(NoteActivate {
                    block_index: index,
                    line,
                    center: matches!(activation, NoteCursorActivation::Center(_)),
                });
            }
        }
    });
}

fn use_surface_effects(ws: WorkspaceState) {
    let ui = FileUi::from(());
    let mut panel_focus_revision = ws.panel_focus_revision;
    let mut hover_diag = ws.lg.hover_diag;

    let mut panel_event = use_file_ui_field(ui, |state| state.panel.panel.as_ref());
    use_effect(move || {
        if let Some(state) = panel_event.next() {
            let focus = state.focus;
            if focus.revision <= panel_focus_revision() {
                return;
            }
            panel_focus_revision.set(focus.revision);
            spawn(async move {
                Platform::Sleep(0).await;
                match focus.target {
                    FilePanelFocusTarget::None => {}
                    FilePanelFocusTarget::References => {
                        () = <()>::from(FocusClaim::from("refs-panel"));
                    }
                    FilePanelFocusTarget::Editor => <()>::from(FocusClaim::from(EditorFocus::FILE)),
                }
            });
        }
    });

    let mut directory_event = use_file_ui_field(ui, |state| state.document.directory.as_ref());
    use_effect(move || {
        if let Some(d) = directory_event.next() {
            hover_diag.set(None);
            if (ws.sidebar_view)() != SidebarView::Search {
                () = <()>::from(FocusClaim::from(DirectoryKeys::ELEMENT_ID));
            }
            let index = usize::try_from(d.selected).unwrap_or_default();
            let _ = bool::from(HostEffect::ScrollIntoView {
                element: format!("dir-row-{index}"),
            });
        }
    });

    let mut media_event = use_file_ui_field(ui, |state| state.document.media.as_ref());
    use_effect(move || {
        if media_event.next().is_some() {
            hover_diag.set(None);
        }
    });

    let mut last_resize = ws.vp.last_resize;
    use_effect(move || {
        let cell = (ws.vp.cell_dims)();
        let total_lines = (ws.vp.total_lines)();
        let size = ws.vp.dom.geometry.read().size;
        let (cw, ch) = (cell.narrow, cell.height);
        if !bool::from(cell) || size.0 <= 0.0 {
            return;
        }
        let gutter = usize::from(GutterWidth(total_lines)) as f64 * cw + 48.0;
        let next = FileResizeEvent {
            char_height: ch as f32,
            viewport_height: size.1 as f32,
            wrap_columns: ((size.0 - gutter - 32.0).max(cw) / cw)
                .floor()
                .min(u16::MAX as f64) as u16,
        };
        let previous = last_resize.peek().clone();
        if (previous.char_height - next.char_height).abs() <= 0.01
            && (previous.viewport_height - next.viewport_height).abs() <= 0.01
            && previous.wrap_columns == next.wrap_columns
        {
            return;
        }
        last_resize.set(next.clone());
        let _ = send(&next);
    });
}
