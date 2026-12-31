use std::collections::HashMap;

use dioxus::html::geometry::ClientPoint;
use dioxus::prelude::*;
use vmux_api::editor::{CursorPos, KeymapKind, SelSpan};
use vmux_contract::event::{
    CompletionItem, FileNoteEditRequest, FilePanelPick, NoteBlock, NoteBlockKind,
};
use vmux_git::event::GitLineStatus;
use vmux_markdown::InlineSource;
use vmux_ui::diff::DiffTone;
use vmux_ui::dom::DocumentSelection;
use vmux_ui::hooks::send;

use super::inline::{NoteCaret, NoteInlineNodes, RenderedNoteBlock};
use super::{
    BlockPlacement, ListPlacement, NoteBlockDiffMarker, NoteCursor, NoteEditBlockClass,
    NotePointerLine, RenderedPlacement, SourcePlacement,
};
use crate::text::CellCharIndex;
use crate::ui::markdown::{CaretStyle, ListEditLine, ListLineHit, NoteLineChunks};
use crate::ui::note_text::{NoteCharOffset, NoteSelectionRanges};
use crate::ui::text_style::GitLineTone;

#[component]
pub(in crate::ui) fn NoteBlockView(
    note_blocks: Memo<Vec<NoteBlock>>,
    diff_markers: ReadSignal<HashMap<u32, GitLineStatus>>,
    index: usize,
    editing: bool,
    source_cursor: ReadSignal<CursorPos>,
    source_selections: ReadSignal<Vec<SelSpan>>,
    note_diff_marker: Option<GitLineStatus>,
    keymap: KeymapKind,
    note_cursor: NoteCursor,
    mut note_dragging: Signal<bool>,
    comp_open: bool,
    comp_filtered: Vec<CompletionItem>,
    comp_sel_clamped: usize,
) -> Element {
    use_drop(move || {
        let mut mounted = note_cursor.mounted;
        if let Ok(mut elements) = mounted.try_write() {
            elements.remove(&index);
        }
    });
    let Some(note_block) = note_blocks.read().get(index).cloned() else {
        return rsx! {};
    };
    let current = if editing {
        *source_cursor.read()
    } else {
        CursorPos::default()
    };
    let selections = if editing {
        source_selections.read().clone()
    } else {
        Vec::new()
    };
    let active_edit_line = if editing {
        (note_cursor.edit_line)().unwrap_or(current.line)
    } else {
        0
    };
    let is_list = matches!(note_block.block, NoteBlockKind::List { .. });
    let is_live_inline = matches!(
        note_block.block,
        NoteBlockKind::Paragraph { .. } | NoteBlockKind::Heading { .. }
    );
    let start = note_block.start_line;
    let end = note_block.end_line;
    let note_diff_marker_class = NoteBlockDiffMarker::from((&*diff_markers.read(), start, end))
        .0
        .map(|marker| match DiffTone::from(GitLineTone(marker)) {
            DiffTone::Added => "bg-success",
            DiffTone::Modified | DiffTone::Staged => "bg-warning",
            DiffTone::Deleted => "bg-destructive",
        });
    let source = note_block.source.clone();
    let pointer_source = source.clone();
    let live_pointer_source = source.clone();
    let live_down_source = if editing {
        source.clone()
    } else {
        String::new()
    };
    let pointer_block = note_block.block.clone();
    let edit_lines = if !editing {
        Vec::new()
    } else if is_list {
        let raw = source
            .lines()
            .nth(active_edit_line.saturating_sub(start) as usize)
            .unwrap_or_default();
        let prefix = Option::<(usize, usize)>::from(InlineSource {
            source: raw,
            ..Default::default()
        })
        .map_or(0, |(_, prefix)| prefix);
        vec![(
            active_edit_line,
            raw.chars().skip(prefix).collect::<String>(),
            prefix as u32,
        )]
    } else if source.is_empty() {
        vec![(start, String::new(), 0)]
    } else {
        source
            .lines()
            .enumerate()
            .map(|(offset, raw)| (start + offset as u32, raw.to_string(), 0))
            .collect::<Vec<_>>()
    };
    let edit_class = NoteEditBlockClass::from(&note_block.block).0;
    let heading_level = match &note_block.block {
        NoteBlockKind::Heading { level, .. } => Some(*level),
        _ => None,
    };
    let (live_nodes, live_source, live_caret, live_selections) = if editing && is_live_inline {
        (
            Vec::from(InlineSource {
                source: &source,
                heading_level,
                target: 0,
            }),
            source.chars().collect::<Vec<_>>(),
            NoteCharOffset::from((source.as_str(), start, current.line, current.char_col)).0,
            NoteSelectionRanges::from((source.as_str(), start, selections.as_slice())).0,
        )
    } else {
        (Vec::new(), Vec::new(), 0, Vec::new())
    };
    let caret_width_class = <&str>::from(CaretStyle(keymap));
    let caret_class = CaretStyle::BAR;
    let line_chunks = |line: u32, raw: &str, prefix: u32| {
        let full_line = source
            .lines()
            .nth(line.saturating_sub(start) as usize)
            .unwrap_or(raw);
        let selection = selections
            .iter()
            .find(|selection| selection.line == line)
            .map(|selection| SelSpan {
                line: selection.line,
                row: selection.row,
                start: (CellCharIndex::from((full_line, selection.start)).0 as u32)
                    .saturating_sub(prefix),
                end: if selection.end == u32::MAX {
                    u32::MAX
                } else {
                    (CellCharIndex::from((full_line, selection.end)).0 as u32)
                        .saturating_sub(prefix)
                },
            });
        NoteLineChunks::from((
            raw,
            (line == current.line).then_some(current.char_col.saturating_sub(prefix)),
            selection,
        ))
        .0
    };
    let list_edit = match edit_lines.first() {
        Some((line, raw, prefix)) if is_list => Some(ListEditLine {
            line: *line,
            chunks: line_chunks(*line, raw, *prefix),
            caret_width_class: caret_width_class.to_string(),
        }),
        _ => None,
    };
    let mut block_height = use_signal(|| 0.0f64);
    let ListLineHit(list_hit) = use_context_provider(|| ListLineHit(Signal::new(None)));
    let marker_prefix = move |source: &str, line: u32| {
        let raw = source
            .lines()
            .nth(line.saturating_sub(start) as usize)
            .unwrap_or_default();
        if is_list {
            Option::<(usize, usize)>::from(InlineSource {
                source: raw,
                ..Default::default()
            })
            .map_or(0, |(_, prefix)| prefix as u32)
        } else {
            0
        }
    };
    let on_line_down = EventHandler::new(move |(line, at, extend): (u32, ClientPoint, bool)| {
        note_dragging.set(true);
        let (line_source, prefix) = note_blocks.peek().get(index).map_or_else(
            || (String::new(), 0),
            |block| {
                let raw = block
                    .source
                    .lines()
                    .nth(line.saturating_sub(block.start_line) as usize)
                    .unwrap_or_default();
                let prefix = if matches!(block.block, NoteBlockKind::List { .. }) {
                    Option::<(usize, usize)>::from(InlineSource {
                        source: raw,
                        ..Default::default()
                    })
                    .map_or(0, |(_, prefix)| prefix as u32)
                } else {
                    0
                };
                (raw.to_string(), prefix)
            },
        );
        let () = From::from(SourcePlacement {
            cursor: note_cursor,
            element_id: format!("note-line-{line}"),
            line,
            source: line_source,
            prefix,
            at,
            extend,
        });
    });

    rsx! {
        div {
            id: "note-block-{index}",
            "data-note-block": "{index}",
            "data-vmux-scroll-section": matches!(note_block.block, NoteBlockKind::Heading { .. }).then(|| start.to_string()),
            class: "relative flow-root w-full cursor-text",
            onmounted: move |event: Event<MountedData>| {
                let mut mounted = note_cursor.mounted;
                mounted.write().insert(index, event.data());
            },
            onresize: move |event: Event<ResizeData>| {
                if let Ok(size) = event.get_border_box_size() {
                    block_height.set(size.height);
                }
            },
            onclick: move |event: Event<MouseData>| {
                event.stop_propagation();
                if editing && is_live_inline {
                    let _ = send(&FileNoteEditRequest);
                    let () = From::from(BlockPlacement {
                        cursor: note_cursor,
                        index,
                        start_line: start,
                        source: live_pointer_source.clone(),
                        at: event.client_coordinates(),
                    });
                    return;
                }
                if bool::from(DocumentSelection) {
                    return;
                }
                let at = event.client_coordinates();
                if !editing {
                    let () = From::from(RenderedPlacement {
                        cursor: note_cursor,
                        index,
                        start,
                        source: pointer_source.clone(),
                        at,
                        extend: event.modifiers().shift(),
                    });
                    return;
                }
                let line = NotePointerLine::from((
                    event.element_coordinates(),
                    block_height(),
                    start,
                    end,
                    &pointer_block,
                    list_hit(),
                ))
                .0;
                let _ = send(&FileNoteEditRequest);
                if is_list && line != active_edit_line {
                    let source = pointer_source
                        .lines()
                        .nth(line.saturating_sub(start) as usize)
                        .unwrap_or_default()
                        .to_string();
                    let () = From::from(ListPlacement {
                        cursor: note_cursor,
                        line,
                        source,
                        at,
                    });
                    return;
                }
                let line_source = pointer_source
                    .lines()
                    .nth(line.saturating_sub(start) as usize)
                    .unwrap_or_default()
                    .to_string();
                let () = From::from(SourcePlacement {
                    cursor: note_cursor,
                    element_id: format!("note-line-{line}"),
                    line,
                    source: line_source,
                    prefix: marker_prefix(&pointer_source, line),
                    at,
                    extend: false,
                });
            },
            if let Some(marker_class) = note_diff_marker_class {
                span {
                    class: "pointer-events-none absolute -left-4 bottom-1 top-1 w-[3px] rounded-full opacity-80 {marker_class}"
                }
            }
            RenderedNoteBlock {
                block: note_block.block.clone(),
                index,
                hidden_list_line: (editing && is_list).then_some(active_edit_line),
                invisible: editing && !is_list,
                list_edit,
                on_line_down,
            }
            if editing && !is_list {
                div {
                    class: "visible absolute inset-0 z-10 flex items-center cursor-text overflow-visible",
                    if is_live_inline {
                        div {
                            id: "note-live-block-{index}",
                            "data-note-edit-block": "{index}",
                            class: "w-full min-w-0 shrink-0 {edit_class}",
                            onclick: move |event: Event<MouseData>| {
                                event.stop_propagation();
                                event.prevent_default();
                            },
                            onpointerdown: move |event: Event<PointerData>| {
                                event.stop_propagation();
                                event.prevent_default();
                                note_dragging.set(true);
                                let () = From::from(BlockPlacement {
                                    cursor: note_cursor,
                                    index,
                                    start_line: start,
                                    source: live_down_source.clone(),
                                    at: event.client_coordinates(),
                                });
                            },
                            onmousedown: move |event: Event<MouseData>| {
                                event.stop_propagation();
                                event.prevent_default();
                            },
                            span {
                                "data-note-line-text": "true",
                                class: "inline",
                                NoteInlineNodes {
                                    source: live_source.clone(),
                                    nodes: live_nodes.clone(),
                                    caret: live_caret,
                                    selections: live_selections.clone(),
                                    caret_width_class: caret_width_class.to_string(),
                                }
                                if live_caret == live_source.len() as u32 {
                                    NoteCaret { width_class: caret_width_class.to_string() }
                                }
                            }
                        }
                    } else {
                        div {
                            class: "w-full min-w-0 shrink-0 {edit_class}",
                            for (line, raw, prefix) in edit_lines.iter() {
                                {
                                    let line = *line;
                                    let prefix = *prefix;
                                    let chunks = line_chunks(line, raw, prefix);
                                    let line_class = if !is_list
                                        && matches!(note_block.block, NoteBlockKind::List { .. })
                                    {
                                        "my-1 min-h-[1lh] w-full whitespace-pre-wrap break-words"
                                    } else {
                                        "min-h-[1lh] w-full whitespace-pre-wrap break-words"
                                    };
                                    rsx! {
                                        div {
                                            key: "{line}",
                                            id: "note-line-{line}",
                                            "data-note-edit-line": "{line}",
                                            class: line_class,
                                            onclick: move |event: Event<MouseData>| {
                                                event.stop_propagation();
                                                event.prevent_default();
                                            },
                                            onpointerdown: move |event: Event<PointerData>| {
                                                event.stop_propagation();
                                                event.prevent_default();
                                                on_line_down.call((
                                                    line,
                                                    event.client_coordinates(),
                                                    event.modifiers().shift(),
                                                ));
                                            },
                                            onpointermove: move |event: Event<PointerData>| {
                                                if !note_dragging() {
                                                    return;
                                                }
                                                on_line_down.call((
                                                    line,
                                                    event.client_coordinates(),
                                                    true,
                                                ));
                                            },
                                            onmousedown: move |event: Event<MouseData>| {
                                                event.stop_propagation();
                                                event.prevent_default();
                                            },
                                            span {
                                                "data-note-line-text": "true",
                                                class: "inline-block min-w-[1ch]",
                                                for (chunk_index, chunk) in chunks.iter().enumerate() {
                                                    if chunk.caret_before {
                                                        span {
                                                            key: "caret-{chunk_index}",
                                                            id: CaretStyle::ID,
                                                            class: "relative inline-block h-[1.15em] w-0 scroll-mb-8 scroll-mt-8 align-text-bottom",
                                                            span { class: "{caret_class} {caret_width_class}" }
                                                        }
                                                    }
                                                    if !chunk.text.is_empty() {
                                                        span {
                                                            key: "text-{chunk_index}",
                                                            class: if chunk.selected { "bg-primary/20" } else { "" },
                                                            "{chunk.text}"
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
                    if comp_open && !comp_filtered.is_empty() {
                        div {
                            class: "absolute left-0 top-full z-40 mt-1 max-h-56 min-w-56 overflow-auto rounded-lg bg-background/95 py-1 text-xs text-foreground/90 ring-1 ring-inset ring-primary/20 backdrop-blur-2xl shadow-lg",
                            for (item_index, item) in comp_filtered.iter().enumerate() {
                                div {
                                    key: "note-completion-{item_index}",
                                    class: if item_index == comp_sel_clamped { "flex items-center gap-2 bg-primary/15 px-3 py-1" } else { "flex items-center gap-2 px-3 py-1" },
                                    onmousedown: move |event: Event<MouseData>| {
                                        event.prevent_default();
                                        let _ = send(&FilePanelPick { index: item_index as u32 });
                                    },
                                    span { class: "truncate", "{item.label}" }
                                    span { class: "ml-auto truncate text-[10px] text-foreground/40", "{item.detail}" }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
