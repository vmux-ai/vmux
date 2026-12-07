use dioxus::prelude::*;

use crate::demos;
use crate::framework::{
    ArchitectureDiagram, CodeBlock, DebugCards, ExamplesGrid, FooterLinks, LicenseCards,
    TutorialFigure,
};
use crate::i18n::{t, t_or};
use crate::site::{TryInVmuxButton, run_prompt_deep_link};
use crate::video_player::ChapterVideoPlayer;

use super::parser::parse_blocks;
use super::{MdxBlock, MdxTag};

pub fn resolve_text(raw: &str) -> String {
    if let Some(key) = raw.strip_prefix("t:") {
        t(key).to_string()
    } else {
        raw.to_string()
    }
}

pub fn resolve_attr(tag: &MdxTag, key: &str, i18n_key: &str) -> String {
    if let Some(k) = tag.attr(i18n_key) {
        if let Some(fallback) = tag.attr(key) {
            t_or(k, fallback)
        } else {
            t(k).to_string()
        }
    } else if let Some(val) = tag.attr(key) {
        resolve_text(val)
    } else {
        String::new()
    }
}

#[derive(Clone, PartialEq)]
enum InlineSegment {
    Text(String),
    Code(String),
    Strong(String),
    Link { label: String, href: String },
}

fn parse_inline(input: &str) -> Vec<InlineSegment> {
    let mut out = Vec::new();
    let mut rest = input;
    let mut plain = String::new();
    while !rest.is_empty() {
        if let Some(after) = rest.strip_prefix('`')
            && let Some(end) = after.find('`')
        {
            if !plain.is_empty() {
                out.push(InlineSegment::Text(std::mem::take(&mut plain)));
            }
            out.push(InlineSegment::Code(after[..end].to_string()));
            rest = &after[end + 1..];
            continue;
        }
        if let Some(after) = rest.strip_prefix("**")
            && let Some(end) = after.find("**")
        {
            if !plain.is_empty() {
                out.push(InlineSegment::Text(std::mem::take(&mut plain)));
            }
            out.push(InlineSegment::Strong(after[..end].to_string()));
            rest = &after[end + 2..];
            continue;
        }
        if let Some(after) = rest.strip_prefix('[')
            && let Some(mid) = after.find("](")
            && let Some(end) = after[mid + 2..].find(')')
        {
            if !plain.is_empty() {
                out.push(InlineSegment::Text(std::mem::take(&mut plain)));
            }
            let label = after[..mid].to_string();
            let href = after[mid + 2..mid + 2 + end].to_string();
            out.push(InlineSegment::Link { label, href });
            rest = &after[mid + 2 + end + 1..];
            continue;
        }
        let ch = rest.chars().next().unwrap();
        plain.push(ch);
        rest = &rest[ch.len_utf8()..];
    }
    if !plain.is_empty() {
        out.push(InlineSegment::Text(plain));
    }
    out
}

#[component]
fn InlineText(text: String) -> Element {
    let segments = parse_inline(&resolve_text(&text));
    rsx! {
        for segment in segments {
            match segment {
                InlineSegment::Text(s) => rsx! { "{s}" },
                InlineSegment::Code(c) => rsx! {
                    code { class: "rounded bg-surface px-1.5 py-0.5 font-mono text-[0.9em] text-text", "{c}" }
                },
                InlineSegment::Strong(s) => rsx! {
                    strong { class: "font-semibold text-text", "{s}" }
                },
                InlineSegment::Link { label, href } => rsx! {
                    a {
                        class: "font-medium text-link underline decoration-link/40 underline-offset-2 hover:text-link-hover",
                        href: "{href}",
                        "{label}"
                    }
                },
            }
        }
    }
}

#[component]
pub fn MdxBlocks(blocks: Vec<MdxBlock>) -> Element {
    rsx! {
        for block in blocks {
            match block {
                MdxBlock::Heading { level, text } => {
                    let resolved = resolve_text(&text);
                    if level == 2 {
                        rsx! {
                            h3 { class: "mt-7 font-mono text-xs uppercase tracking-[0.12em] text-text-faint",
                                "{resolved}"
                            }
                        }
                    } else {
                        rsx! {
                            h3 { class: "mt-8 text-lg font-semibold tracking-[-0.01em] text-text",
                                "{resolved}"
                            }
                        }
                    }
                }
                MdxBlock::Paragraph(text) => rsx! {
                    p { class: "mt-3 text-xs leading-relaxed text-text-muted sm:text-sm",
                        InlineText { text }
                    }
                },
                MdxBlock::BulletList(items) => rsx! {
                    ul { class: "mt-3 list-disc space-y-1.5 pl-5 text-xs leading-relaxed text-text-muted sm:text-sm",
                        for item in items {
                            li { InlineText { text: item } }
                        }
                    }
                },
                MdxBlock::Table { headers, rows } => rsx! {
                    div { class: "mt-3 overflow-x-auto rounded-xl border border-border",
                        table { class: "w-full border-collapse text-left text-xs sm:text-sm",
                            thead { class: "border-b border-border bg-surface/70 font-mono text-[11px] uppercase tracking-[0.08em] text-text-faint",
                                tr {
                                    for header in headers {
                                        th { class: "px-4 py-2.5 font-medium", "{resolve_text(&header)}" }
                                    }
                                }
                            }
                            tbody { class: "divide-y divide-border",
                                for row in rows {
                                    tr { class: "bg-bg/40",
                                        for (col_idx, cell) in row.into_iter().enumerate() {
                                            if col_idx == 0 {
                                                td { class: "whitespace-nowrap px-4 py-2.5 font-mono text-xs font-medium text-text",
                                                    "{resolve_text(&cell)}"
                                                }
                                            } else if col_idx == 2 {
                                                td { class: "px-4 py-2.5 font-mono text-[11px] text-text-faint",
                                                    "{resolve_text(&cell)}"
                                                }
                                            } else {
                                                td { class: "px-4 py-2.5 text-xs leading-relaxed text-text-muted",
                                                    "{resolve_text(&cell)}"
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                },
                MdxBlock::CodeFence {
                    lang,
                    label,
                    code,
                    toast_key,
                    try_prompt,
                    try_url,
                } => {
                    let resolved_url = try_url.or_else(|| try_prompt.map(|p| run_prompt_deep_link(&p)));
                    rsx! {
                        div { class: "mt-5",
                            CodeBlock {
                                label: resolve_text(&label),
                                lang,
                                code,
                                toast: t(&toast_key).to_string(),
                                try_url: resolved_url,
                            }
                        }
                    }
                }
                MdxBlock::Tag(tag) => rsx! { MdxTagView { tag } },
            }
        }
    }
}

#[component]
fn MdxTagView(tag: MdxTag) -> Element {
    match tag.name.as_str() {
        "ChapterVideo" => {
            let slug = tag.attr("demo").unwrap_or_default();
            let data = demos::catalog();
            let media_base = data.effective_media_base_url().to_string();
            let side_chapters = tag.flag("side_chapters");
            if let Some(entry) = data.find(slug) {
                rsx! {
                    div { class: "mt-6",
                        ChapterVideoPlayer {
                            entry,
                            media_base_url: media_base,
                            always_mounted: false,
                            side_chapters,
                        }
                    }
                }
            } else {
                rsx! {}
            }
        }
        "ArchitectureDiagram" => rsx! {
            div { class: "mt-6 overflow-x-auto rounded-2xl border border-border bg-surface/60 p-4 sm:p-6",
                ArchitectureDiagram {}
            }
        },
        "IpcFlow" => rsx! {
            div { class: "mt-5 flex flex-wrap items-center gap-2 rounded-xl border border-border bg-surface/60 px-4 py-3 font-mono text-[11px] text-text-muted",
                span { class: "rounded-md border border-border bg-bg px-2 py-1 text-text", "Dioxus #[component]" }
                span { class: "text-text-faint", "— send_ui_event →" }
                span { class: "rounded-md border border-border bg-bg px-2 py-1 text-text", "On<UiEvent<E>>" }
                span { class: "text-text-faint", "→" }
                span { class: "rounded-md border border-border bg-bg px-2 py-1 text-text", "ECS Component" }
                span { class: "text-text-faint", "— UiStateWriter →" }
                span { class: "rounded-md border border-border bg-bg px-2 py-1 text-text", "use_ui_state::<S>()" }
            }
        },
        "Tip" => {
            let text = resolve_text(&tag.body);
            rsx! {
                p { class: "mt-3 font-mono text-xs text-text-faint", "{text}" }
            }
        }
        "Callout" => {
            let kind = tag.attr("kind").unwrap_or("note");
            let label = tag
                .attr("title")
                .map(resolve_text)
                .unwrap_or_else(|| kind.to_uppercase());
            rsx! {
                div { class: "mt-5 rounded-xl border border-border bg-surface/60 px-4 py-3",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.1em] text-text-faint", "{label}" }
                    p { class: "mt-1.5 text-xs leading-relaxed text-text-muted sm:text-sm",
                        InlineText { text: tag.body.clone() }
                    }
                }
            }
        }
        "Figure" => {
            let src = tag.attr("src").unwrap_or_default().to_string();
            let alt = tag.attr("alt").unwrap_or_default().to_string();
            let caption = resolve_attr(&tag, "caption", "caption_key");
            rsx! {
                TutorialFigure { src, alt, caption }
            }
        }
        "Cards" => {
            let cols = tag.attr("cols").unwrap_or("2");
            let style = tag.attr("style").unwrap_or("box");
            let grid_class = match cols {
                "3" => "mt-5 grid gap-4 sm:grid-cols-2 lg:grid-cols-3",
                _ => "mt-6 grid gap-4 sm:grid-cols-2",
            };
            let cards: Vec<MdxTag> = parse_blocks(&tag.body)
                .unwrap_or_default()
                .into_iter()
                .filter_map(|block| match block {
                    MdxBlock::Tag(child) if child.name == "Card" => Some(child),
                    _ => None,
                })
                .collect();
            rsx! {
                div { class: "{grid_class}",
                    for card in cards {
                        {
                            let title = resolve_attr(&card, "title", "title_key");
                            let body = if !card.body.is_empty() {
                                resolve_text(&card.body)
                            } else {
                                resolve_attr(&card, "body", "body_key")
                            };
                            let mono = card.flag("mono");
                            let title_class = if mono {
                                "font-mono text-xs font-medium text-text"
                            } else {
                                "text-sm font-medium text-text"
                            };
                            if style == "border" {
                                rsx! {
                                    div { class: "border-l-2 border-border pl-3.5",
                                        p { class: "{title_class}", "{title}" }
                                        p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{body}" }
                                    }
                                }
                            } else {
                                rsx! {
                                    div { class: "rounded-xl border border-border bg-surface/50 p-4",
                                        p { class: "{title_class}", "{title}" }
                                        p { class: "mt-1.5 text-xs leading-relaxed text-text-muted", "{body}" }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
        "Anchor" => {
            let id = tag.attr("id").unwrap_or_default();
            rsx! {
                div { id: "{id}", class: "scroll-mt-24" }
            }
        }
        "ExamplesGrid" => rsx! { ExamplesGrid {} },
        "DebugCards" => rsx! { DebugCards {} },
        "LicenseCards" => rsx! { LicenseCards {} },
        "FooterLinks" => rsx! { FooterLinks {} },
        "TryInVmux" => {
            let url = tag
                .attr("url")
                .map(str::to_string)
                .or_else(|| tag.attr("prompt").map(run_prompt_deep_link))
                .unwrap_or_else(|| "vmux://start/".to_string());
            rsx! {
                div { class: "group/try mt-4",
                    TryInVmuxButton { url }
                }
            }
        }
        _ => rsx! {},
    }
}
