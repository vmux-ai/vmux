use dioxus::prelude::*;
use vmux_api::terminal::CursorStyle;
use vmux_ui::hooks::send;

use super::Viewport;
use crate::event::{TermCursor, TermLinkOpenRequest, TermSelectionRange, TermSpan};
use crate::render_model::TermSpanPresentation;
use crate::ui::state::TerminalRowState;

#[component]
pub(super) fn TerminalRow(
    doc_row: u32,
    history: u32,
    row: TerminalRowState,
    selection: Memo<Option<TermSelectionRange>>,
    cols: Memo<u16>,
    cursor_style: CursorStyle,
) -> Element {
    let line = &row.line;
    let selected_cols = Viewport::row_selection_cols(&selection(), doc_row, history, cols());

    rsx! {
        div {
            class: "relative isolate h-[var(--ch,1.2em)] whitespace-pre",
            for (span_idx, span) in line.spans.iter().enumerate() {
                if let Some(background) = TermSpanPresentation::background_overlay(span) {
                    div {
                        key: "bg-{span_idx}",
                        class: "{background.class}",
                        style: "{background.style}",
                    }
                }
            }
            for (span_idx, span) in line.spans.iter().enumerate() {
                TermSpanView {
                    span: span.clone(),
                    span_idx,
                    cursor: row.cursor.clone(),
                    cursor_style,
                }
            }
            if let Some((sel_start, sel_end)) = selected_cols {
                div {
                    class: "pointer-events-none absolute inset-y-0 bg-white/25",
                    style: "left:calc(var(--cw, 1ch) * {sel_start});width:calc(var(--cw, 1ch) * {sel_end - sel_start});",
                }
            }
            for link in line.links.iter() {
                {
                    let url = link.url.clone();
                    let start = link.start_col;
                    let width = link.end_col.saturating_sub(link.start_col).saturating_add(1);
                    rsx! {
                        div {
                            key: "lnk-{start}",
                            class: "absolute inset-y-0 z-[2] cursor-pointer hover:border-b-2 hover:border-primary",
                            style: "left:calc(var(--cw, 1ch) * {start});width:calc(var(--cw, 1ch) * {width});",
                            onmousedown: move |e: Event<MouseData>| {
                                e.stop_propagation();
                                e.prevent_default();
                            },
                            onclick: move |e: Event<MouseData>| {
                                e.stop_propagation();
                                e.prevent_default();
                                let _ = send(&TermLinkOpenRequest { url: url.clone() });
                            },
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn TermSpanView(
    span: TermSpan,
    span_idx: usize,
    cursor: Option<TermCursor>,
    cursor_style: CursorStyle,
) -> Element {
    let span = &span;
    let cursor = cursor.as_ref();
    let presentation = TermSpanPresentation::foreground(span);
    let classes = &presentation.classes;
    let style = &presentation.style;

    if let Some(cursor) = cursor
        && cursor.visible
        && Viewport::span_contains_col(span, cursor.col)
    {
        let offset = Viewport::span_char_offset_for_col(span, cursor.col);
        let chars = span.text.chars().collect::<Vec<_>>();
        let before = chars[..offset.min(chars.len())].iter().collect::<String>();
        let after = chars
            .get(offset.saturating_add(1)..)
            .unwrap_or(&[])
            .iter()
            .collect::<String>();
        let cursor_ch = if cursor.ch.is_empty() {
            " ".to_string()
        } else {
            cursor.ch.clone()
        };
        let (cursor_classes, cursor_style_attr) = presentation.cursor(cursor_style);

        return rsx! {
            if !before.is_empty() {
                span {
                    class: "relative z-[1] {classes}",
                    style: "{style}",
                    "{before}"
                }
            }
            span {
                class: "relative z-[1] {cursor_classes}",
                style: "{cursor_style_attr}",
                "{cursor_ch}"
            }
            if !after.is_empty() {
                span {
                    class: "relative z-[1] {classes}",
                    style: "{style}",
                    "{after}"
                }
            }
        };
    }

    rsx! {
        span {
            key: "{span_idx}",
            class: "relative z-[1] {classes}",
            style: "{style}",
            "{span.text}"
        }
    }
}
