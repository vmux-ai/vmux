use crate::cn::cn;
use crate::components::code::ShellCode;
use crate::components::copy::CopyButton;
use dioxus::prelude::*;
use vmux_markdown::{Block, Document, Inline, Parser, TableAlign};

#[component]
pub fn MarkdownView(
    source: String,
    #[props(default)] on_link_click: Option<EventHandler<String>>,
    #[props(default)] class: String,
) -> Element {
    let document = Document::from((Parser::PROSE, source.as_str()));
    let blocks: Vec<Block> = document.blocks.into_iter().map(|pb| pb.block).collect();
    rsx! {
        div {
            "data-vmux-markdown-view": "",
            class: cn(["space-y-3 text-sm leading-relaxed text-foreground", class.as_str()]),
            for (index, block) in blocks.into_iter().enumerate() {
                MarkdownBlockView { key: "md-block-{index}", block, on_link_click }
            }
        }
    }
}

#[component]
fn MarkdownBlockView(
    block: Block,
    #[props(default)] on_link_click: Option<EventHandler<String>>,
) -> Element {
    match block {
        Block::Heading { level, inlines } => {
            let class = match level {
                1 => "text-xl font-semibold tracking-tight text-foreground",
                2 => "text-lg font-semibold tracking-tight text-foreground",
                3 => "text-base font-semibold text-foreground",
                _ => "text-sm font-semibold text-foreground",
            };
            rsx! {
                div { role: "heading", aria_level: "{level}", class,
                    MarkdownInlinesView { inlines, on_link_click }
                }
            }
        }
        Block::Paragraph { inlines } => rsx! {
            p { class: "text-sm leading-relaxed text-foreground-secondary",
                MarkdownInlinesView { inlines, on_link_click }
            }
        },
        Block::List { ordered, items, .. } => {
            let list_class = if ordered {
                "list-decimal space-y-1 pl-5 text-sm"
            } else {
                "list-disc space-y-1 pl-5 text-sm"
            };
            rsx! {
                ul { class: list_class,
                    for (idx, item) in items.into_iter().enumerate() {
                        li { key: "md-li-{idx}", class: "space-y-1",
                            if let Some(checked) = item.task {
                                input {
                                    r#type: "checkbox",
                                    checked,
                                    disabled: true,
                                    class: "mr-2 size-3.5 align-middle accent-primary",
                                }
                            }
                            for (b_idx, child) in item.blocks.into_iter().enumerate() {
                                MarkdownBlockView { key: "md-li-b-{b_idx}", block: child, on_link_click }
                            }
                        }
                    }
                }
            }
        }
        Block::CodeBlock(code_block) => rsx! {
            div { class: "overflow-hidden rounded-lg bg-surface-subtle ring-1 ring-border-subtle",
                div { class: "flex items-center justify-between border-b border-border-subtle px-3 py-1 text-[11px] text-muted-foreground",
                    span { class: "font-mono", "{code_block.lang}" }
                    CopyButton { text: code_block.code.clone() }
                }
                div { class: "p-3",
                    ShellCode { source: code_block.code }
                }
            }
        },
        Block::BlockQuote { blocks } => rsx! {
            blockquote { class: "space-y-2 border-l-2 border-primary-border pl-3 text-muted-foreground",
                for (idx, child) in blocks.into_iter().enumerate() {
                    MarkdownBlockView { key: "md-bq-{idx}", block: child, on_link_click }
                }
            }
        },
        Block::Table {
            aligns,
            header,
            rows,
        } => rsx! {
            div { class: "overflow-x-auto rounded-lg ring-1 ring-border-subtle",
                table { class: "w-full border-collapse text-left text-ui-xs",
                    thead { class: "border-b border-border-subtle bg-surface-subtle font-medium text-muted-foreground",
                        tr {
                            for (col_idx, cell) in header.into_iter().enumerate() {
                                {
                                    let align_class = match aligns.get(col_idx).copied().unwrap_or(TableAlign::None) {
                                        TableAlign::Center => "text-center",
                                        TableAlign::Right => "text-right",
                                        TableAlign::None | TableAlign::Left => "text-left",
                                    };
                                    rsx! {
                                        th { key: "md-th-{col_idx}", class: cn(["px-3 py-2", align_class]),
                                            MarkdownInlinesView { inlines: cell, on_link_click }
                                        }
                                    }
                                }
                            }
                        }
                    }
                    tbody {
                        for (row_idx, row) in rows.into_iter().enumerate() {
                            tr { key: "md-tr-{row_idx}", class: "border-b border-border-subtle last:border-b-0",
                                for (col_idx, cell) in row.into_iter().enumerate() {
                                    td { key: "md-td-{row_idx}-{col_idx}", class: "px-3 py-2 text-foreground",
                                        MarkdownInlinesView { inlines: cell, on_link_click }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        },
        Block::ThematicBreak => rsx! {
            hr { class: "border-border-subtle" }
        },
        Block::Html { raw } => rsx! {
            pre { class: "overflow-x-auto rounded-md bg-surface-subtle p-2 font-mono text-ui-xs text-muted-foreground", "{raw}" }
        },
    }
}

#[component]
fn MarkdownInlinesView(
    inlines: Vec<Inline>,
    #[props(default)] on_link_click: Option<EventHandler<String>>,
) -> Element {
    rsx! {
        for (idx, inline) in inlines.into_iter().enumerate() {
            match inline {
                Inline::Text(text) => rsx! { span { key: "in-{idx}", "{text}" } },
                Inline::Code(code) => rsx! {
                    code { key: "in-{idx}", class: "rounded bg-surface-hover px-1 py-0.5 font-mono text-[0.85em] text-foreground", "{code}" }
                },
                Inline::Strong(children) => rsx! {
                    strong { key: "in-{idx}", class: "font-semibold",
                        MarkdownInlinesView { inlines: children, on_link_click }
                    }
                },
                Inline::Emphasis(children) => rsx! {
                    em { key: "in-{idx}", class: "italic",
                        MarkdownInlinesView { inlines: children, on_link_click }
                    }
                },
                Inline::Strikethrough(children) => rsx! {
                    del { key: "in-{idx}", class: "line-through text-muted-foreground",
                        MarkdownInlinesView { inlines: children, on_link_click }
                    }
                },
                Inline::Link { href, inlines: children } => {
                    match <&str>::try_from(vmux_markdown::Url(&href)) {
                        Ok(safe_href) => {
                            let safe_href = safe_href.to_string();
                            let target = safe_href.clone();
                            rsx! {
                                a {
                                    key: "in-{idx}",
                                    href: safe_href,
                                    rel: "noopener noreferrer",
                                    class: "text-primary underline decoration-primary/40 underline-offset-2 hover:decoration-primary",
                                    onclick: move |event| {
                                        if let Some(handler) = on_link_click {
                                            event.prevent_default();
                                            handler.call(target.clone());
                                        }
                                    },
                                    MarkdownInlinesView { inlines: children, on_link_click }
                                }
                            }
                        }
                        Err(()) => rsx! {
                            span { key: "in-{idx}", class: "text-muted-foreground",
                                MarkdownInlinesView { inlines: children, on_link_click }
                            }
                        },
                    }
                }
                Inline::WikiLink { target, inlines: children, .. } => {
                    let dest = target.clone();
                    rsx! {
                        button {
                            key: "in-{idx}",
                            r#type: "button",
                            class: "cursor-pointer text-primary underline decoration-primary/40 underline-offset-2 hover:decoration-primary",
                            onclick: move |_| {
                                if let Some(handler) = on_link_click {
                                    handler.call(dest.clone());
                                }
                            },
                            if children.is_empty() {
                                "{target}"
                            } else {
                                MarkdownInlinesView { inlines: children, on_link_click }
                            }
                        }
                    }
                }
                Inline::Image { alt, .. } => rsx! {
                    span { key: "in-{idx}", class: "text-muted-foreground", "[{alt}]" }
                },
                Inline::SoftBreak => rsx! { span { key: "in-{idx}", " " } },
                Inline::HardBreak => rsx! { br { key: "in-{idx}" } },
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn MarkdownLinksFixture() -> Element {
        rsx! {
            MarkdownView {
                source: "[bad](javascript:alert(1)) [bad2](data:text/html,<script>) [proto](/\\evil.com) [ok](https://vmux.ai)".to_string(),
            }
        }
    }

    #[test]
    fn markdown_view_sanitizes_dangerous_link_schemes() {
        let mut dom = VirtualDom::new(MarkdownLinksFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("https://vmux.ai"), "{html}");
        assert!(!html.contains("javascript:"), "{html}");
        assert!(!html.contains("data:text/html"), "{html}");
        assert!(!html.contains("evil.com"), "{html}");
    }
}
