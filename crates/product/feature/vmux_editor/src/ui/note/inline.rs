use crate::ui::markdown::{CaretStyle, ListEditLine, NoteBlockContent};
use dioxus::html::geometry::ClientPoint;
use dioxus::prelude::*;
use vmux_contract::event::NoteBlockKind;

use super::NoteSourceChunk;
use crate::ui::note_text::{NoteInlineKind, NoteInlineNode};

#[component]
pub(super) fn NoteCaret(width_class: String) -> Element {
    let caret_class = CaretStyle::BAR;
    rsx! {
        span {
            id: CaretStyle::ID,
            class: "relative inline-block h-[1.15em] w-0 scroll-mb-8 scroll-mt-8 align-text-bottom",
            span { class: "{caret_class} {width_class}" }
        }
    }
}

#[component]
pub(super) fn NoteSourceRange(
    source: Vec<char>,
    start: u32,
    end: u32,
    caret: u32,
    selections: Vec<(u32, u32)>,
    caret_width_class: String,
) -> Element {
    let source = source.as_slice();
    let selections = selections.as_slice();
    let caret_width_class = caret_width_class.as_str();
    let chunks = NoteSourceChunk::note_source_chunks(source, start, end, caret, selections);
    rsx! {
        for (index, chunk) in chunks.iter().enumerate() {
            if chunk.caret_before {
                NoteCaret { width_class: caret_width_class.to_string() }
            }
            if !chunk.text.is_empty() {
                span {
                    key: "source-{start}-{index}",
                    class: if chunk.selected { "bg-current/20" } else { "" },
                    "{chunk.text}"
                }
            }
        }
    }
}

#[component]
pub(super) fn NoteInlineNodes(
    source: Vec<char>,
    nodes: Vec<NoteInlineNode>,
    caret: u32,
    selections: Vec<(u32, u32)>,
    caret_width_class: String,
) -> Element {
    let nodes = nodes.as_slice();
    rsx! {
            for (index, node) in nodes.iter().enumerate() {
                match node {
                    NoteInlineNode::Text { start, end } => rsx! {
                        span { key: "text-{index}",
                            NoteSourceRange {
        source: source.to_vec(),
        start: *start,
        end: *end,
        caret,
        selections: selections.to_vec(),
        caret_width_class: caret_width_class.to_string(),
    }
                        }
                    },
                    NoteInlineNode::Syntax {
                        kind,
                        start,
                        prefix_end,
                        suffix_start,
                        end,
                        children,
                    } => {
                        let reveal = *start <= caret && caret <= *end;
                        let inline_class = match *kind {
                            NoteInlineKind::BlockMarker | NoteInlineKind::Escape => "",
                            NoteInlineKind::Code => {
                                "rounded bg-foreground/10 px-1 py-0.5 font-mono text-[0.85em] text-primary"
                            }
                            NoteInlineKind::Strong => "font-semibold text-foreground",
                            NoteInlineKind::Emph => "italic",
                            NoteInlineKind::Strike => "line-through opacity-70",
                            NoteInlineKind::Link | NoteInlineKind::WikiLink => {
                                "text-primary underline decoration-primary/40 underline-offset-2"
                            }
                        };
                        rsx! {
                            span { key: "syntax-{index}", class: inline_class,
                                span { class: if reveal { "text-foreground/55" } else { "hidden" },
                                    NoteSourceRange {
        source: source.to_vec(),
        start: *start,
        end: *prefix_end,
        caret,
        selections: selections.to_vec(),
        caret_width_class: caret_width_class.to_string(),
    }
                                }
                                NoteInlineNodes {
        source: source.to_vec(),
        nodes: children.to_vec(),
        caret,
        selections: selections.to_vec(),
        caret_width_class: caret_width_class.to_string(),
    }
                                span { class: if reveal { "text-foreground/55" } else { "hidden" },
                                    NoteSourceRange {
        source: source.to_vec(),
        start: *suffix_start,
        end: *end,
        caret,
        selections: selections.to_vec(),
        caret_width_class: caret_width_class.to_string(),
    }
                                }
                            }
                        }
                    }
                }
            }
        }
}

#[component]
pub(super) fn RenderedNoteBlock(
    block: NoteBlockKind,
    index: usize,
    hidden_list_line: Option<u32>,
    invisible: bool,
    #[props(default)] list_edit: Option<ListEditLine>,
    #[props(default)] on_line_down: Option<EventHandler<(u32, ClientPoint, bool)>>,
) -> Element {
    rsx! {
        div { class: if invisible { "invisible" } else { "" },
            NoteBlockContent {
                block: block.clone(),
                block_key: index,
                hidden_list_line,
                list_edit,
                on_line_down,
            }
        }
    }
}
