use dioxus::html::input_data::MouseButton;
use dioxus::prelude::*;
use vmux_api::editor::KeymapKind;
use vmux_api::input::KeyStroke;
use vmux_contract::event::{CompletionItem, FileNoteEditDismissRequest, KnowledgeLinkOpen};
use vmux_ui::dom::DocumentSelection;
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::{KeyClaimed, PressedKey, send};
use vmux_ui::i18n::translate;
use vmux_ui::ime::{ImeComposition, ImeKeyHandled};

use super::SCROLL_ID;
use super::model::WorkspaceState;
use crate::event::DocumentTextInput;
use crate::ui::input::{EditorFocus, EditorInput};
use crate::ui::note::{
    BlankLineSlot, NearestBlockPlacement, NoteBlankLine, NoteBlockView, NoteProperties,
};
use crate::ui::outline_navigation::OutlineMeasure;

const NARROW_NOTE_PROPERTIES_THRESHOLD_PX: f64 = 560.0;

#[component]
pub(super) fn WorkspaceNotePane(
    document_revision: u64,
    comp_open: bool,
    comp_filtered: Vec<CompletionItem>,
    comp_sel_clamped: usize,
) -> Element {
    let ws = use_context::<WorkspaceState>();
    let mut note_dragging = ws.cn.note_dragging;
    let mut narrow_pane = use_signal(|| false);
    let active = (ws.cn.note_cursor.active)();
    let source_position = (ws.cn.source_cursor)();
    let properties = (ws.cn.note_properties)();
    let blocks = ws.cn.note_blocks.read();
    let block_count = blocks.len();
    let frontmatter_title = properties
        .iter()
        .find(|prop| prop.key.eq_ignore_ascii_case("title"))
        .and_then(|prop| prop.values.first())
        .map(|val| val.trim().to_ascii_lowercase())
        .filter(|val| !val.is_empty());
    let skip_leading_h1 = frontmatter_title.as_deref().is_some_and(|fm_title| {
        blocks.first().is_some_and(|block| {
            matches!(
                block.block,
                vmux_contract::event::NoteBlockKind::Heading { level: 1, .. }
            ) && block
                .source
                .trim_start_matches('#')
                .trim()
                .to_ascii_lowercase()
                == fm_title
        })
    });
    let properties_open = (ws.cn.note_properties_open)();
    drop(blocks);
    let blank_line_slot = (ws.cn.note_cursor.editing)()
        .then(|| BlankLineSlot::from((ws.cn.note_blocks.read().as_slice(), source_position.line)).0)
        .flatten();
    rsx! {
        div {
            id: SCROLL_ID,
            class: "file-mode-note-enter min-h-0 flex-1 overflow-auto px-6 pb-28 pt-8 sm:px-10 sm:pt-12",
            onmounted: move |_| {
                let () = From::from(OutlineMeasure(ws.outline_navigation));
            },
            onresize: move |event: Event<ResizeData>| {
                let () = From::from(OutlineMeasure(ws.outline_navigation));
                if let Ok(size) = event.get_border_box_size()
                    && size.width.is_finite()
                    && size.width > 0.0
                {
                    let is_narrow = size.width < NARROW_NOTE_PROPERTIES_THRESHOLD_PX;
                    if *narrow_pane.peek() != is_narrow {
                        narrow_pane.set(is_narrow);
                        if is_narrow && *(ws.cn.note_properties_open.peek()) {
                            let _ = send(&vmux_contract::event::FileNotePropertiesToggleRequest);
                        }
                    }
                }
            },
            onscroll: move |_| {
                let () = From::from(OutlineMeasure(ws.outline_navigation));
            },
            onclick: move |event| {
                if bool::from(DocumentSelection) {
                    return;
                }
                let () = From::from(NearestBlockPlacement {
                    cursor: ws.cn.note_cursor,
                    blocks: ws.cn.note_blocks.read().clone(),
                    at: event.client_coordinates(),
                    extend: event.modifiers().shift(),
                });
            },
            onpointermove: move |event: Event<PointerData>| {
                if !note_dragging() {
                    return;
                }
                if !event.held_buttons().contains(MouseButton::Primary) {
                    note_dragging.set(false);
                }
            },
            onpointerup: move |_| note_dragging.set(false),
            onpointercancel: move |_| note_dragging.set(false),
            div {
                class: "mx-auto max-w-[42rem] font-sans text-[15.5px] leading-[1.75] text-foreground/90",
                NoteProperties {
                    properties,
                    open: properties_open,
                    drafts: (ws.cn.note_property_drafts)(),
                }
                if blank_line_slot == Some(0) {
                    NoteBlankLine {
                        key: "blank-{source_position.line}",
                        line: source_position.line,
                        col: source_position.char_col,
                        keymap: (ws.cn.keymap)(),
                    }
                }
                for index in 0..block_count {
                    {
                        let cursor_in_block = ws
                            .cn
                            .note_blocks
                            .read()
                            .get(index)
                            .is_some_and(|block| {
                                block.start_line <= source_position.line
                                    && source_position.line < block.end_line
                            });
                        let editing = (ws.cn.note_cursor.editing)()
                            && Some(index as u32) == active
                            && cursor_in_block;
                        let hide_duplicate_h1 =
                            index == 0 && properties_open && skip_leading_h1 && !editing;
                        rsx! {
                            if !hide_duplicate_h1 {
                                NoteBlockView {
                                    key: "block-{index}",
                                    note_blocks: ws.cn.note_blocks,
                                    diff_markers: ws.lg.git_line_markers,
                                    index,
                                    editing,
                                    source_cursor: ws.cn.source_cursor,
                                    source_selections: ws.cn.source_sel,
                                    keymap: (ws.cn.keymap)(),
                                    note_cursor: ws.cn.note_cursor,
                                    note_dragging: ws.cn.note_dragging,
                                    comp_open: editing && comp_open,
                                    comp_filtered: if editing {
                                        comp_filtered.clone()
                                    } else {
                                        Vec::new()
                                    },
                                    comp_sel_clamped,
                                }
                            }
                            if blank_line_slot == Some(index + 1) {
                                NoteBlankLine {
                                    key: "blank-{source_position.line}",
                                    line: source_position.line,
                                    col: source_position.char_col,
                                    keymap: (ws.cn.keymap)(),
                                }
                            }
                        }
                    }
                }
                textarea {
                    id: EditorFocus::FILE_INPUT_ID,
                    readonly: (ws.doc.read_only)(),
                    value: "{ws.typed}",
                    onmounted: move |event: Event<MountedData>| {
                        let mut field = ws.vp.dom.field;
                        field.set(Some(event.data()));
                    },
                    class: "pointer-events-none absolute left-0 top-0 h-px w-px resize-none overflow-hidden border-0 bg-transparent p-0 opacity-0 outline-none",
                    autocomplete: "off",
                    autocapitalize: "off",
                    spellcheck: "false",
                    oncompositionstart: move |_| {
                        let _ = ImeComposition::from((ws.ime, true));
                    },
                    oncompositionend: move |event: Event<CompositionData>| {
                        let _ = ImeComposition::from((ws.ime, false));
                        let text = event.data().data();
                        if !text.is_empty()
                            && send(&DocumentTextInput {
                                revision: document_revision,
                                text,
                            })
                            .is_ok()
                        {
                            let mut typed = ws.typed;
                            typed.set(String::new());
                        }
                    },
                    oninput: move |event: Event<FormData>| {
                        if bool::from(ws.ime) {
                            return;
                        }
                        let text = event.value();
                        if !text.is_empty()
                            && send(&DocumentTextInput {
                                revision: document_revision,
                                text,
                            })
                            .is_ok()
                        {
                            let mut typed = ws.typed;
                            typed.set(String::new());
                        }
                    },
                    onkeydown: move |event: Event<KeyboardData>| {
                        event.stop_propagation();
                        if ImeKeyHandled::from((ws.ime, &event)).0 {
                            return;
                        }
                        let _ = KeyClaimed::from((&ws.keys.claim, &event, |_| false));
                        if !event.default_action_enabled() {
                            return;
                        }
                        if event.key() == Key::Escape {
                            event.prevent_default();
                            if (ws.cn.keymap)() != KeymapKind::Vim {
                                let _ = send(&FileNoteEditDismissRequest);
                            }
                            if let Some(stroke) = Option::<KeyStroke>::from(PressedKey(&event.data()))
                            {
                                let _ = send(&stroke);
                            }
                            if (ws.cn.keymap)() == KeymapKind::Vim {
                                () = <()>::from(FocusClaim::from(EditorFocus::FILE));
                            } else {
                                () = <()>::from(FocusClaim::from(EditorFocus::CONTAINER));
                            }
                            return;
                        }
                        let _ = bool::from(EditorInput(
                            document_revision,
                            &event,
                            (ws.cn.ed_mode)(),
                        ));
                    },
                }
                if !(ws.cn.note_references)().is_empty() {
                    div { class: "mt-12 border-t border-border/60 pt-6",
                        div { class: "mb-2.5 px-1 text-[11px] font-medium tracking-wide text-muted-foreground/75", {translate("editor-references")} }
                        div { class: "flex flex-col divide-y divide-border/50 overflow-hidden rounded-xl border border-border/70 bg-card/55",
                            for reference in (ws.cn.note_references)() {
                                {
                                    let open_path = reference.path.clone();
                                    let open_title = reference.title.clone();
                                    let open_line = reference.line;
                                    rsx! {
                                        button {
                                            key: "{reference.path}:{reference.line}:{reference.unlinked}",
                                            r#type: "button",
                                            class: "px-3.5 py-2.5 text-left text-xs text-foreground/80 transition-colors hover:bg-foreground/[0.03] hover:text-foreground",
                                            title: "{reference.path}",
                                            onclick: move |_| {
                                                let _ = send(&KnowledgeLinkOpen {
                                                    path: open_path.clone(),
                                                    title: open_title.clone(),
                                                    line: Some(open_line),
                                                    create: false,
                                                });
                                            },
                                            div { class: "flex items-center gap-2",
                                                span { class: "min-w-0 flex-1 truncate text-[13px] font-medium", "{reference.title}" }
                                                if reference.unlinked {
                                                    span { class: "shrink-0 rounded-full bg-warning/10 px-1.5 py-0.5 text-[9px] uppercase tracking-wide text-warning", "Unlinked" }
                                                }
                                            }
                                            if !reference.preview.is_empty() {
                                                div { class: "mt-0.5 line-clamp-2 text-[11px] leading-relaxed text-muted-foreground", "{reference.preview}" }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
