use std::collections::BTreeMap;

use dioxus::prelude::*;
use regex::RegexBuilder;
use vmux_api::terminal::CursorStyle;
use vmux_ui::hooks::send;

use super::RowSelection;
use crate::event::{TermCursor, TermLinkOpenRequest, TermSelectionRange, TermSpan};
use crate::render_model::{SpanBackgroundOverlay, TermSpanPresentation};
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
    let selected_cols = Option::from(RowSelection {
        range: selection(),
        doc_row,
        history,
        total_cols: cols(),
    });

    rsx! {
        div {
            class: "relative isolate h-[var(--ch,1.2em)] whitespace-pre",
            for (span_idx, span) in line.spans.iter().enumerate() {
                if let Ok(background) = SpanBackgroundOverlay::try_from(span) {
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
    let presentation = TermSpanPresentation::from(span);
    let classes = &presentation.classes;
    let style = &presentation.style;

    let end_col = if span.grid_cols > 0 {
        span.col + span.grid_cols
    } else {
        span.col + span.text.chars().count() as u16
    };
    if let Some(cursor) = cursor
        && cursor.visible
        && cursor.col >= span.col
        && cursor.col < end_col
    {
        let (start, end) = <(usize, usize)>::from(super::SpanCursorRange(span, cursor.col));
        let chars = span.text.chars().collect::<Vec<_>>();
        let before = chars[..start.min(chars.len())].iter().collect::<String>();
        let after = chars.get(end..).unwrap_or(&[]).iter().collect::<String>();
        let cursor_ch = if cursor.ch.is_empty() {
            " ".to_string()
        } else {
            cursor.ch.clone()
        };
        let cursor_pres = TermSpanPresentation::from((&presentation, cursor_style));
        let (cursor_classes, cursor_style_attr) = (cursor_pres.classes, cursor_pres.style);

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

pub(super) struct TerminalExcerpt<'a>(
    pub(super) &'a BTreeMap<u32, TerminalRowState>,
    pub(super) Option<TermSelectionRange>,
    pub(super) u32,
    pub(super) &'a str,
);

impl From<&TerminalRowState> for String {
    fn from(row: &TerminalRowState) -> Self {
        let mut text = Self::new();
        for span in &row.line.spans {
            text.push_str(&span.text);
        }
        text
    }
}

impl From<TerminalExcerpt<'_>> for String {
    fn from(TerminalExcerpt(rows, selection, history, pattern): TerminalExcerpt<'_>) -> Self {
        let mut lines = Vec::new();
        for (doc_row, row) in rows {
            let line = Self::from(row).trim_end().to_string();
            if line.is_empty() {
                continue;
            }
            if let Some(range) = selection {
                let Some(screen_row) = doc_row.checked_sub(history) else {
                    continue;
                };
                let low = u32::from(range.start_row.min(range.end_row));
                let high = u32::from(range.start_row.max(range.end_row));
                if screen_row < low || screen_row > high {
                    continue;
                }
            }
            lines.push(line);
        }
        let trimmed = pattern.trim();
        if selection.is_none()
            && !trimmed.is_empty()
            && let Ok(regex) = RegexBuilder::new(trimmed).case_insensitive(true).build()
        {
            lines.retain(|line| regex.is_match(line));
        }
        let start = lines.len().saturating_sub(40);
        lines[start..].join("\n")
    }
}
