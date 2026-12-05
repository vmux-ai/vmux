use std::sync::LazyLock;

use dioxus::prelude::*;
use syntect::easy::HighlightLines;
use syntect::highlighting::ThemeSet;
use syntect::html::{IncludeBackground, styled_line_to_highlighted_html};
use syntect::parsing::SyntaxSet;
use syntect::util::LinesWithEndings;
use vmux_markdown::{Block, Heading as ParsedHeading, Inline, ListItem, MarkdownParser};

static SYNTAXES: LazyLock<SyntaxSet> = LazyLock::new(SyntaxSet::load_defaults_newlines);
static THEMES: LazyLock<ThemeSet> = LazyLock::new(ThemeSet::load_defaults);

include!(concat!(env!("OUT_DIR"), "/mermaid.rs"));

pub struct Diagram;

impl Diagram {
    pub fn svg(source: &str) -> Option<&'static str> {
        let wanted = source.trim_end();
        for (diagram, svg) in DIAGRAMS {
            if diagram.trim_end() == wanted {
                return Some(svg);
            }
        }
        None
    }
}

fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

pub fn highlight_code(lang: &str, code: &str) -> String {
    let token = lang.split([' ', '\t', ',']).next().unwrap_or(lang);
    let syntax = SYNTAXES
        .find_syntax_by_token(token)
        .unwrap_or_else(|| SYNTAXES.find_syntax_plain_text());
    let theme = &THEMES.themes["base16-ocean.dark"];
    let mut hl = HighlightLines::new(syntax, theme);
    let mut out = String::new();
    for line in LinesWithEndings::from(code) {
        let Ok(ranges) = hl.highlight_line(line, &SYNTAXES) else {
            return escape_html(code);
        };
        match styled_line_to_highlighted_html(&ranges, IncludeBackground::No) {
            Ok(html) => out.push_str(&html),
            Err(_) => return escape_html(code),
        }
    }
    out
}

#[derive(Clone, PartialEq)]
pub struct Heading {
    pub level: u8,
    pub text: String,
    pub id: String,
}

pub fn headings(content: &str) -> Vec<Heading> {
    let mut out = Vec::new();
    for heading in MarkdownParser::parse_prose(content).headings {
        if heading.level == 2 || heading.level == 3 {
            out.push(Heading {
                level: heading.level,
                text: heading.text,
                id: heading.slug,
            });
        }
    }
    out
}

#[component]
fn Blocks(blocks: Vec<Block>) -> Element {
    rsx! {
        for block in blocks {
            BlockView { block }
        }
    }
}

#[component]
fn BlockView(block: Block) -> Element {
    match block {
        Block::Heading { level, inlines } => rsx! { HeadingBlock { level, inlines } },
        Block::Paragraph { inlines } => {
            if let [Inline::Image { src, alt }] = inlines.as_slice() {
                return rsx! { ImageFigure { src: src.clone(), alt: alt.clone() } };
            }
            rsx! { p { class: "my-4 leading-relaxed", Inlines { inlines } } }
        }
        Block::BlockQuote { blocks } => rsx! {
            blockquote { class: "my-5 border-l-2 border-border-strong bg-surface px-4 py-2 text-text-muted",
                Blocks { blocks }
            }
        },
        Block::CodeBlock(code) => rsx! { CodeBlockView { language: code.lang, code: code.code } },
        Block::List {
            ordered,
            start,
            items,
        } => rsx! { ListBlock { ordered, start, items } },
        Block::ThematicBreak => rsx! { hr { class: "border-0 border-t border-border my-8" } },
        Block::Table { header, rows, .. } => rsx! { TableBlock { header, rows } },
        Block::Html { raw } => {
            rsx! { p { class: "my-4 whitespace-pre-wrap text-text-muted", "{raw}" } }
        }
    }
}

#[component]
fn Inlines(inlines: Vec<Inline>) -> Element {
    rsx! {
        for inline in inlines {
            InlineView { inline }
        }
    }
}

#[component]
fn InlineView(inline: Inline) -> Element {
    match inline {
        Inline::Text(text) => rsx! { "{text}" },
        Inline::Code(text) => rsx! {
            code { class: "rounded border border-border bg-code-bg px-1.5 py-0.5 font-mono text-[0.85em] text-text", "{text}" }
        },
        Inline::Strong(inlines) => {
            rsx! { strong { class: "font-semibold text-text", Inlines { inlines } } }
        }
        Inline::Emphasis(inlines) => rsx! { em { class: "italic", Inlines { inlines } } },
        Inline::Strikethrough(inlines) => {
            rsx! { s { class: "line-through opacity-70", Inlines { inlines } } }
        }
        Inline::Link { href, inlines } => {
            let resolved = crate::docs::Doc::target(&href);
            let external = resolved.starts_with("http");
            rsx! {
                a {
                    class: "text-link underline underline-offset-2 transition-colors duration-150 hover:text-link-hover",
                    href: "{resolved}",
                    target: if external { "_blank" },
                    rel: if external { "noopener noreferrer" },
                    Inlines { inlines }
                }
            }
        }
        Inline::WikiLink { inlines, .. } => rsx! { Inlines { inlines } },
        Inline::Image { src, alt } => rsx! {
            span { class: "my-6 block overflow-hidden rounded-xl border border-border bg-surface/50 p-2 sm:p-3",
                img {
                    src: "{src}",
                    alt: "{alt}",
                    loading: "lazy",
                    class: "block h-auto w-full rounded-lg",
                }
            }
        },
        Inline::SoftBreak => rsx! { " " },
        Inline::HardBreak => rsx! { br {} },
    }
}

#[component]
fn HeadingBlock(level: u8, inlines: Vec<Inline>) -> Element {
    let id = ParsedHeading::slugify(&Inline::plain_text(&inlines));
    match level {
        1 => {
            rsx! { h1 { id: "{id}", class: "scroll-mt-6 text-3xl sm:text-4xl font-bold tracking-tight mt-10 mb-4", Inlines { inlines } } }
        }
        2 => {
            rsx! { h2 { id: "{id}", class: "group scroll-mt-6 text-2xl font-semibold tracking-tight mt-10 mb-3 pb-2 border-b border-border", Inlines { inlines } CopyLink { id: id.clone() } } }
        }
        3 => {
            rsx! { h3 { id: "{id}", class: "group scroll-mt-6 mt-6 mb-2 text-lg font-semibold text-text", Inlines { inlines } CopyLink { id: id.clone() } } }
        }
        4 => {
            rsx! { h4 { id: "{id}", class: "scroll-mt-6 text-base font-semibold mt-5 mb-2", Inlines { inlines } } }
        }
        5 => {
            rsx! { h5 { id: "{id}", class: "scroll-mt-6 text-sm font-semibold uppercase tracking-wide text-text-muted mt-4 mb-1", Inlines { inlines } } }
        }
        _ => {
            rsx! { h6 { id: "{id}", class: "scroll-mt-6 text-sm font-semibold text-text-muted mt-4 mb-1", Inlines { inlines } } }
        }
    }
}

#[component]
fn CodeBlockView(language: String, code: String) -> Element {
    if language == "mermaid"
        && let Some(svg) = Diagram::svg(&code)
    {
        return rsx! { DiagramFigure { svg: svg.to_string() } };
    }
    let html = highlight_code(&language, &code);
    rsx! {
        div { class: "group relative my-5",
            CodeCopyButton { text: code }
            pre { class: "bg-code-bg border border-border rounded-lg p-4 overflow-x-auto transition-colors duration-200 hover:border-border-strong",
                code { class: "font-mono text-sm leading-relaxed", dangerous_inner_html: "{html}" }
            }
        }
    }
}

#[component]
fn CodeCopyButton(text: String) -> Element {
    let copy = crate::hooks::use_clipboard_copy();
    let mut copied = use_signal(|| false);
    let mut epoch = use_signal(|| 0u64);
    let is_copied = copied();
    let class = if is_copied {
        "action-spring animate-pill-pop absolute right-3 top-3 z-10 inline-flex items-center gap-1.5 rounded-full border border-link/60 bg-bg/90 px-2.5 py-1 font-sans text-xs font-medium text-link shadow-md backdrop-blur-md opacity-100 pointer-events-auto active:scale-[0.95]"
    } else {
        "action-spring absolute right-3 top-3 z-10 inline-flex items-center gap-1.5 rounded-full border border-border-strong bg-bg/85 px-2.5 py-1 font-sans text-xs font-medium text-text-muted shadow-md backdrop-blur-md opacity-0 translate-y-0.5 pointer-events-none group-hover:opacity-100 group-hover:translate-y-0 group-hover:pointer-events-auto group-focus-within:opacity-100 group-focus-within:translate-y-0 group-focus-within:pointer-events-auto focus:opacity-100 focus:pointer-events-auto hover:border-text-muted hover:bg-surface-hover hover:text-text active:scale-[0.95]"
    };
    rsx! {
        button {
            r#type: "button",
            class: "{class}",
            onclick: move |_| {
                copy(text.clone());
                let next_epoch = epoch() + 1;
                epoch.set(next_epoch);
                copied.set(true);
                crate::hooks::schedule_after_ms(1800, move || {
                    if *epoch.peek() == next_epoch {
                        copied.set(false);
                    }
                });
            },
            if is_copied {
                "Copied"
            } else {
                "Copy"
            }
        }
    }
}

#[component]
fn ListBlock(ordered: bool, start: u64, items: Vec<ListItem>) -> Element {
    let rendered = rsx! {
        for item in items {
            li { class: "leading-relaxed",
                for block in item.blocks {
                    match block {
                        Block::Paragraph { inlines } => rsx! { Inlines { inlines } },
                        other => rsx! { BlockView { block: other } },
                    }
                }
            }
        }
    };
    if ordered {
        rsx! { ol { start: "{start}", class: "list-decimal pl-6 my-4 space-y-1.5", {rendered} } }
    } else {
        rsx! { ul { class: "list-disc pl-6 my-4 space-y-1.5", {rendered} } }
    }
}

#[component]
fn TableBlock(header: Vec<Vec<Inline>>, rows: Vec<Vec<Vec<Inline>>>) -> Element {
    rsx! {
        div { class: "my-6 overflow-x-auto",
            table { class: "w-full text-sm border-collapse",
                thead {
                    tr {
                        for inlines in header {
                            th { class: "text-left font-semibold text-text border-b border-border px-3 py-2", Inlines { inlines } }
                        }
                    }
                }
                tbody {
                    for row in rows {
                        tr {
                            for inlines in row {
                                td { class: "align-top border-b border-border px-3 py-2 text-text-muted", Inlines { inlines } }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn CopyLink(id: String) -> Element {
    let copy = crate::hooks::use_copy_link();
    rsx! {
        button {
            r#type: "button",
            aria_label: "Copy link to this section",
            class: "action-spring ml-2 inline-flex items-center align-middle text-text-muted opacity-0 hover:text-accent active:scale-90 group-hover:opacity-100 focus-visible:opacity-100",
            onclick: move |_| copy.call(id.clone()),
            svg {
                width: "15",
                height: "15",
                view_box: "0 0 24 24",
                fill: "none",
                stroke: "currentColor",
                stroke_width: "2",
                stroke_linecap: "round",
                stroke_linejoin: "round",
                path { d: "M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71" }
                path { d: "M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71" }
            }
        }
    }
}

#[component]
fn ImageFigure(src: String, alt: String) -> Element {
    rsx! {
        figure { class: "my-6 overflow-hidden rounded-xl border border-border bg-surface/50 p-2 sm:p-3",
            img {
                src: "{src}",
                alt: "{alt}",
                loading: "lazy",
                class: "block h-auto w-full rounded-lg",
            }
            if !alt.is_empty() {
                figcaption { class: "mt-2.5 px-1 text-center text-xs text-text-faint",
                    "{alt}"
                }
            }
        }
    }
}

#[component]
fn DiagramFigure(svg: String) -> Element {
    let mut zoomed = use_signal(|| false);
    rsx! {
        figure {
            class: "action-spring group my-6 overflow-x-auto rounded-xl border border-border bg-surface/60 p-4 sm:p-6 cursor-zoom-in hover:border-border-strong hover:bg-surface/80 active:scale-[0.995]",
            tabindex: "0",
            role: "button",
            aria_label: "Open the diagram at full size",
            onclick: move |_| zoomed.set(true),
            onkeydown: move |event| {
                let key = event.key();
                if key == Key::Enter || key == Key::Character(" ".to_string()) {
                    zoomed.set(true);
                }
            },
            div { class: "diagram-svg", dangerous_inner_html: "{svg}" }
            figcaption { class: "mt-3 text-right font-mono text-[11px] text-text-faint opacity-70 transition-opacity duration-200 group-hover:opacity-100",
                "Click to expand"
            }
        }
        if zoomed() {
            div {
                class: "animate-fade-in fixed inset-0 z-50 overflow-auto bg-bg/90 p-6 backdrop-blur-md cursor-zoom-out sm:p-10",
                tabindex: "0",
                autofocus: true,
                onclick: move |_| zoomed.set(false),
                onkeydown: move |event| {
                    if event.key() == Key::Escape {
                        zoomed.set(false);
                    }
                },
                div { class: "grid min-h-full w-max min-w-full place-items-center",
                    div { class: "rounded-2xl border border-border-strong bg-surface/90 p-6 shadow-2xl sm:p-8",
                        div { class: "diagram-svg", dangerous_inner_html: "{svg}" }
                    }
                }
            }
        }
    }
}

#[component]
pub fn Markdown(content: String) -> Element {
    let blocks: Vec<Block> = MarkdownParser::parse_prose(&content)
        .blocks
        .into_iter()
        .map(|positioned| positioned.block)
        .collect();
    rsx! {
        div { class: "text-text text-[15px]", Blocks { blocks } }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mounted_markdown_preserves_anchors_structure_links_and_escaped_code() {
        let content = "## **Nested** `heading`\n\n[Guide](dx/getting-started.md) and [Outside](https://example.com)\n\n![Overview](/illustrations/workspace-overview.svg)\n\n- One\n- *Two*\n\n1. Ordered\n2. Next\n\n| Name | Value |\n| --- | --- |\n| Row | **Cell** |\n\n```unknown\n<tag>\n```\n".to_string();
        let sections = headings(&content);
        assert_eq!(sections[0].id, "nested-heading");
        assert_eq!(sections[0].text, "Nested heading");
        let mut dom = VirtualDom::new_with_props(Markdown, MarkdownProps { content });
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        for expected in [
            "id=\"nested-heading\"",
            "<strong",
            "<code",
            "<figure",
            "src=\"/illustrations/workspace-overview.svg\"",
            "alt=\"Overview\"",
            "<figcaption",
            "<ul",
            "<ol",
            "<li",
            "<table",
            "<th ",
            "<td ",
            "Name",
            "Value",
            "Row",
            "Cell",
            "One",
            "Two",
            "Ordered",
            "Next",
            "href=\"/docs/getting-started\"",
            "href=\"https://example.com\"",
            "target=\"_blank\"",
            "rel=\"noopener noreferrer\"",
            "&lt;tag&gt;",
        ] {
            assert!(
                html.contains(expected),
                "missing rendered {expected}: {html}"
            );
        }
    }

    #[test]
    fn highlight_rust_returns_markup() {
        let html = highlight_code("rust", "pub fn x() {}");
        assert!(html.contains("span"));
        assert!(!html.is_empty());
    }

    #[test]
    fn every_published_mermaid_block_resolves_to_an_svg_as_the_parser_yields_it() {
        let mut checked = 0;
        for doc in crate::docs::DOCS {
            for code in MarkdownParser::parse_prose(doc.content).code_blocks() {
                if code.lang != "mermaid" {
                    continue;
                }
                assert!(
                    Diagram::svg(&code.code).is_some_and(|svg| svg.contains("<svg")),
                    "{}: a mermaid block has no build-time SVG, so the page shows its source:\n{}",
                    doc.slug,
                    code.code
                );
                checked += 1;
            }
        }
        assert!(
            checked > 0,
            "no mermaid blocks found, so this proves nothing"
        );
    }
}
