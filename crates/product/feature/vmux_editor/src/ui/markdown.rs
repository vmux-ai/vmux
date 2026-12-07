use dioxus::html::geometry::ClientPoint;
use dioxus::prelude::*;
use vmux_api::editor::{KeymapKind, SelSpan};
use vmux_ecs::event::{KnowledgeLinkOpen, NoteBlockKind, NoteInline, NoteListItem, NoteTableAlign};
use vmux_ui::cn::cn;
use vmux_ui::components::checkbox::Checkbox;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use super::text_style::StyledSpanStyle;

pub(super) struct CaretStyle;

impl CaretStyle {
    pub(super) const ID: &str = "note-caret";

    pub(super) const BAR: &str = "pointer-events-none absolute left-0 top-1/2 h-[1em] -translate-y-1/2 rounded-full bg-[var(--term-cursor,var(--primary))] opacity-80";

    pub(super) fn width(keymap: KeymapKind) -> &'static str {
        match keymap {
            KeymapKind::Vscode => "w-px",
            KeymapKind::Vim => "w-[1.5px]",
        }
    }
}

pub(super) struct HeadingStyle(());

impl HeadingStyle {
    fn hidden_class(class: &'static str, hidden: bool) -> String {
        cn([class, if hidden { "invisible" } else { "" }])
    }

    pub(super) fn class(level: u8) -> &'static str {
        match level {
            1 => {
                "mb-4 mt-2 first:mt-0 text-[2rem] font-semibold leading-[1.2] tracking-[-0.025em] text-foreground"
            }
            2 => {
                "mb-2.5 mt-9 text-[1.35rem] font-semibold leading-[1.3] tracking-[-0.02em] text-foreground"
            }
            3 => {
                "mb-2 mt-6 text-[1.1rem] font-semibold leading-[1.35] tracking-[-0.01em] text-foreground/95"
            }
            4 => "mb-1.5 mt-5 text-base font-semibold text-foreground/90",
            5 => "mb-1 mt-4 text-sm font-semibold text-foreground/85",
            _ => {
                "mb-1 mt-4 text-xs font-semibold uppercase tracking-[0.06em] text-muted-foreground"
            }
        }
    }
}

struct TableAlignmentStyle;

impl TableAlignmentStyle {
    fn of(align: NoteTableAlign) -> &'static str {
        match align {
            NoteTableAlign::Left => "text-align:left",
            NoteTableAlign::Center => "text-align:center",
            NoteTableAlign::Right => "text-align:right",
            NoteTableAlign::None => "",
        }
    }
}

#[derive(Clone, Copy)]
pub struct ListLineHit(pub Signal<Option<u32>>);

#[derive(Clone, PartialEq)]
pub struct ListEditLine {
    pub line: u32,
    pub chunks: Vec<NoteLineChunk>,
    pub caret_width_class: String,
}

#[derive(Clone, PartialEq)]
pub struct NoteLineChunk {
    pub text: String,
    pub selected: bool,
    pub caret_before: bool,
}

impl NoteLineChunk {
    pub fn split(text: &str, caret: Option<u32>, selection: Option<SelSpan>) -> Vec<Self> {
        let chars = text.chars().collect::<Vec<_>>();
        let len = chars.len() as u32;
        let caret = caret.map(|column| column.min(len));
        let selection = selection.map(|span| {
            let start = span.start.min(len);
            let end = if span.end == u32::MAX {
                len
            } else {
                span.end.min(len)
            };
            (start.min(end), start.max(end))
        });
        let mut boundaries = vec![0, len];
        if let Some(caret) = caret {
            boundaries.push(caret);
        }
        if let Some((start, end)) = selection {
            boundaries.push(start);
            boundaries.push(end);
        }
        boundaries.sort_unstable();
        boundaries.dedup();

        let mut chunks = Vec::new();
        for range in boundaries.windows(2) {
            let (start, end) = (range[0], range[1]);
            chunks.push(Self {
                text: chars[start as usize..end as usize].iter().collect(),
                selected: selection.is_some_and(|(from, to)| start < to && end > from),
                caret_before: caret == Some(start),
            });
        }
        if chunks.is_empty() || caret == Some(len) {
            chunks.push(Self {
                text: String::new(),
                selected: false,
                caret_before: caret == Some(len),
            });
        }

        chunks
    }
}

#[component]
pub fn NoteSourceLine(chunks: Vec<NoteLineChunk>, caret_width_class: String) -> Element {
    let caret_class = CaretStyle::BAR;
    rsx! {
        span {
            "data-note-line-text": "true",
            class: "inline-block min-w-[1ch]",
            for (index, chunk) in chunks.iter().enumerate() {
                if chunk.caret_before {
                    span {
                        key: "caret-{index}",
                        id: CaretStyle::ID,
                        class: "relative inline-block h-[1.15em] w-0 scroll-mb-8 scroll-mt-8 align-text-bottom",
                        span { class: "{caret_class} {caret_width_class}" }
                    }
                }
                if !chunk.text.is_empty() {
                    span {
                        key: "text-{index}",
                        class: if chunk.selected { "bg-primary/20" } else { "" },
                        "{chunk.text}"
                    }
                }
            }
        }
    }
}

#[component]
pub fn NoteBlockContent(
    block: NoteBlockKind,
    block_key: usize,
    #[props(default)] hidden: bool,
    #[props(default)] hidden_list_line: Option<u32>,
    #[props(default)] list_edit: Option<ListEditLine>,
    #[props(default)] on_line_down: Option<EventHandler<(u32, ClientPoint, bool)>>,
) -> Element {
    let key = block_key;
    let block = &block;
    match block {
        NoteBlockKind::Heading { level, inlines } => rsx! {
            div { key: "{key}", class: HeadingStyle::hidden_class(HeadingStyle::class(*level), hidden), NoteInlines { inlines: inlines.clone() } }
        },
        NoteBlockKind::Paragraph { inlines } => rsx! {
            p { key: "{key}", class: HeadingStyle::hidden_class("my-3.5", hidden), NoteInlines { inlines: inlines.clone() } }
        },
        NoteBlockKind::List {
            ordered,
            start,
            items,
        } => rsx! {
            NoteList {
                ordered: *ordered,
                start: *start,
                items: items.clone(),
                list_key: key,
                hidden,
                hidden_list_line,
                list_edit: list_edit.clone(),
                on_line_down,
            }
        },
        NoteBlockKind::CodeBlock { lines, .. } => rsx! {
            pre {
                key: "{key}",
                class: HeadingStyle::hidden_class("my-5 overflow-auto rounded-xl border border-border/70 bg-card/80 px-4 py-3.5 font-mono text-[13px] leading-[1.6]", hidden),
                for (line_index, line) in lines.iter().enumerate() {
                    div { key: "{line_index}",
                        for (span_index, span) in line.spans.iter().enumerate() {
                            span { key: "{span_index}", style: StyledSpanStyle::of(span), "{span.text}" }
                        }
                    }
                }
            }
        },
        NoteBlockKind::BlockQuote { blocks } => rsx! {
            blockquote {
                key: "{key}",
                class: HeadingStyle::hidden_class("my-5 border-l-2 border-foreground/25 py-0.5 pl-4 text-foreground/70 italic", hidden),
                for (index, block) in blocks.iter().enumerate() {
                    NoteBlockContent { block: block.clone(), block_key: index, hidden: hidden, hidden_list_line: hidden_list_line }
                }
            }
        },
        NoteBlockKind::Table {
            aligns,
            header,
            rows,
        } => rsx! {
            NoteTable {
                aligns: aligns.clone(),
                header: header.clone(),
                rows: rows.clone(),
                table_key: key,
                hidden,
            }
        },
        NoteBlockKind::ThematicBreak => rsx! {
            hr { key: "{key}", class: HeadingStyle::hidden_class("my-8 border-border/60", hidden) }
        },
        NoteBlockKind::Html { raw } => rsx! {
            div { key: "{key}", class: HeadingStyle::hidden_class("my-3.5 whitespace-pre-wrap text-foreground/60", hidden), "{raw}" }
        },
    }
}

#[component]
fn NoteList(
    ordered: bool,
    start: u64,
    items: Vec<NoteListItem>,
    list_key: usize,
    hidden: bool,
    hidden_list_line: Option<u32>,
    #[props(default)] list_edit: Option<ListEditLine>,
    #[props(default)] on_line_down: Option<EventHandler<(u32, ClientPoint, bool)>>,
) -> Element {
    let key = list_key;
    let items = items.as_slice();
    let hit = try_consume_context::<ListLineHit>();
    let inner = rsx! {
        for (index, item) in items.iter().enumerate() {
            {
                let item_hidden = hidden || hidden_list_line == Some(item.source_line);
                let editing_here = list_edit
                    .as_ref()
                    .filter(|edit| edit.line == item.source_line);
                rsx! {
            li {
                key: "{index}",
                id: "note-list-line-{item.source_line}",
                "data-note-list-line": "{item.source_line}",
                class: "relative my-1",
                onpointerdown: {
                    let line = item.source_line;
                    move |event: Event<PointerData>| {
                        if let Some(ListLineHit(mut hit)) = hit {
                            event.stop_propagation();
                            hit.set(Some(line));
                        }
                    }
                },
                if let Some(checked) = item.task {
                    Checkbox {
                        checked,
                        disabled: true,
                        class: "mr-2 align-middle",
                        attributes: vec![],
                    }
                }
                for (block_index, block) in item.blocks.iter().enumerate() {
                    NoteBlockContent { block: block.clone(), block_key: block_index, hidden: item_hidden, hidden_list_line: hidden_list_line }
                }
                if let Some(edit) = editing_here {
                    ListSourceOverlay { edit: edit.clone(), on_line_down }
                }
            }
                }
            }
        }
    };
    let class = HeadingStyle::hidden_class(
        if ordered {
            "my-3.5 list-decimal pl-6 marker:text-muted-foreground/55"
        } else {
            "my-3.5 list-disc pl-6 marker:text-muted-foreground/55"
        },
        hidden,
    );
    if ordered {
        rsx! { ol { key: "{key}", start: "{start}", class, {inner} } }
    } else {
        rsx! { ul { key: "{key}", class, {inner} } }
    }
}

#[component]
fn ListSourceOverlay(
    edit: ListEditLine,
    on_line_down: Option<EventHandler<(u32, ClientPoint, bool)>>,
) -> Element {
    let line = edit.line;
    rsx! {
        div {
            id: "note-line-{line}",
            "data-note-edit-line": "{line}",
            class: "absolute inset-0 flex min-h-[1lh] w-full items-center cursor-text whitespace-pre-wrap break-words",
            onclick: move |event: Event<MouseData>| {
                event.stop_propagation();
                event.prevent_default();
            },
            onmousedown: move |event: Event<MouseData>| {
                event.stop_propagation();
                event.prevent_default();
            },
            onpointerdown: move |event: Event<PointerData>| {
                event.stop_propagation();
                event.prevent_default();
                let Some(handler) = on_line_down else {
                    return;
                };
                handler.call((
                    line,
                    event.client_coordinates(),
                    event.modifiers().shift(),
                ));
            },
            div { class: "w-full min-w-0 shrink-0",
                NoteSourceLine {
                    chunks: edit.chunks.clone(),
                    caret_width_class: edit.caret_width_class.clone(),
                }
            }
        }
    }
}

#[component]
fn NoteTable(
    aligns: Vec<NoteTableAlign>,
    header: Vec<Vec<NoteInline>>,
    rows: Vec<Vec<Vec<NoteInline>>>,
    table_key: usize,
    hidden: bool,
) -> Element {
    let key = table_key;
    let aligns = aligns.as_slice();
    let header = header.as_slice();
    let rows = rows.as_slice();
    let col_style = |column: usize| {
        aligns
            .get(column)
            .map(|alignment| TableAlignmentStyle::of(*alignment))
            .unwrap_or_default()
            .to_string()
    };
    rsx! {
        div { key: "{key}", class: HeadingStyle::hidden_class("my-5 overflow-auto rounded-xl border border-border/70 bg-card/45", hidden),
            table { class: "w-full border-collapse text-[13px]",
                thead {
                    tr { class: "bg-foreground/[0.03] text-xs text-muted-foreground",
                        for (column, cell) in header.iter().enumerate() {
                            th {
                                key: "{column}",
                                class: "border-b border-border/60 px-3.5 py-2 font-medium",
                                style: col_style(column),
                                NoteInlines { inlines: cell.clone() }
                            }
                        }
                    }
                }
                tbody { class: "divide-y divide-border/50",
                    for (row_index, row) in rows.iter().enumerate() {
                        tr { key: "{row_index}", class: "transition-colors hover:bg-foreground/[0.02]",
                            for (column, cell) in row.iter().enumerate() {
                                td {
                                    key: "{column}",
                                    class: "px-3.5 py-2",
                                    style: col_style(column),
                                    NoteInlines { inlines: cell.clone() }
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
fn NoteInlines(inlines: Vec<NoteInline>) -> Element {
    rsx! {
        for (index , inline) in inlines.iter().enumerate() {
            NoteInlineView { inline: inline.clone(), inline_key: index }
        }
    }
}

#[component]
fn NoteInlineView(inline: NoteInline, inline_key: usize) -> Element {
    let key = inline_key;
    let inline = &inline;
    match inline {
        NoteInline::Text(text) => rsx! { span { key: "{key}", "{text}" } },
        NoteInline::Code(text) => rsx! {
            code {
                key: "{key}",
                class: "rounded-md bg-foreground/[0.06] px-1.5 py-0.5 font-mono text-[0.86em] text-foreground/90",
                "{text}"
            }
        },
        NoteInline::Strong(inlines) => rsx! {
            strong { key: "{key}", class: "font-semibold text-foreground", NoteInlines { inlines: inlines.clone() } }
        },
        NoteInline::Emph(inlines) => rsx! {
            em { key: "{key}", class: "italic", NoteInlines { inlines: inlines.clone() } }
        },
        NoteInline::Strike(inlines) => rsx! {
            s { key: "{key}", class: "line-through opacity-70", NoteInlines { inlines: inlines.clone() } }
        },
        NoteInline::Link {
            href: _,
            inlines,
            knowledge: Some(target),
        } => {
            let open_path = target.path.clone();
            let raw_target = target.target.split('#').next().unwrap_or(&target.target);
            let trimmed_ext = [".markdown", ".mdx", ".md"]
                .into_iter()
                .find_map(|ext| raw_target.strip_suffix(ext))
                .unwrap_or(raw_target);
            let open_title = trimmed_ext
                .rsplit('/')
                .next()
                .filter(|segment| !segment.is_empty())
                .unwrap_or(trimmed_ext)
                .to_string();
            let open_line = target.line;
            let create = !target.exists;
            let disabled = open_path.is_empty();
            let embed = target.embed;
            let exists = target.exists;
            rsx! {
                button {
                    key: "{key}",
                    r#type: "button",
                    disabled,
                    title: if exists { translate("knowledge-open-linked-note") } else { translate("knowledge-create-linked-note") },
                    class: if exists {
                        "inline cursor-pointer rounded bg-foreground/[0.055] px-1 py-0.5 text-foreground underline decoration-foreground/25 underline-offset-[3px] transition-colors hover:bg-foreground/[0.1] hover:decoration-foreground/60"
                    } else {
                        "inline cursor-pointer rounded px-0.5 text-destructive underline decoration-dashed underline-offset-[3px] hover:bg-destructive/10 disabled:cursor-default disabled:opacity-50"
                    },
                    onmousedown: move |event: Event<MouseData>| {
                        event.stop_propagation();
                    },
                    onclick: move |event: Event<MouseData>| {
                        event.stop_propagation();
                        let _ = send(&KnowledgeLinkOpen {
                            path: open_path.clone(),
                            title: open_title.clone(),
                            line: open_line,
                            create,
                        });
                    },
                    if embed { "↳ " }
                    NoteInlines { inlines: inlines.clone() }
                }
            }
        }
        NoteInline::Link {
            href,
            inlines,
            knowledge: None,
        } => {
            if let Some(safe_href) = vmux_markdown::MarkdownUrl(href).sanitize_link() {
                rsx! {
                    a {
                        key: "{key}",
                        href: "{safe_href}",
                        class: "text-foreground underline decoration-foreground/30 underline-offset-[3px] transition-colors hover:decoration-foreground",
                        NoteInlines { inlines: inlines.clone() }
                    }
                }
            } else {
                rsx! {
                    span {
                        key: "{key}",
                        class: "text-muted-foreground",
                        NoteInlines { inlines: inlines.clone() }
                    }
                }
            }
        }
        NoteInline::Image { src, alt } => {
            if let Some(safe_src) = vmux_markdown::MarkdownUrl(src).sanitize_image() {
                rsx! {
                    img { key: "{key}", src: "{safe_src}", alt: "{alt}", class: "inline max-h-6 align-middle" }
                }
            } else {
                rsx! {
                    span { key: "{key}", class: "text-muted-foreground", "{alt}" }
                }
            }
        }
        NoteInline::SoftBreak => rsx! { span { key: "{key}", " " } },
        NoteInline::HardBreak => rsx! { br { key: "{key}" } },
    }
}
