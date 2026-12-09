use dioxus::prelude::*;
use vmux_api::command_bar::OpenRequest;
use vmux_api::page_location::{PageLocationRequest, PageLocationUiState};
use vmux_ecs::event::{FileMediaEvent, FileOpenExternalRequest, NoteInline};
use vmux_ui::hooks::{UiStateBinding, send};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use super::markdown::NoteInlines;

#[component]
pub(super) fn PdfViewerPane(media: FileMediaEvent, display_path: String) -> Element {
    let location = UiStateBinding::<PageLocationUiState>::use_context().state;
    let page = location
        .read()
        .fragment
        .split('&')
        .find_map(|part| {
            part.strip_prefix("page=")
                .and_then(|value| value.parse::<u32>().ok())
                .filter(|number| *number >= 1)
        })
        .unwrap_or(1);
    let abs = media.abs_path.clone();
    let cite_abs = media.abs_path.clone();
    let open_abs = media.abs_path.clone();
    let filename = display_path
        .rsplit('/')
        .next()
        .filter(|name| !name.is_empty())
        .unwrap_or(&display_path)
        .to_string();
    let iframe_src = format!("{}#page={}&view=FitH", media.url, page);
    let cite_name = filename.clone();

    rsx! {
        div { class: "flex h-full min-h-0 w-full flex-1 flex-col bg-background text-foreground",
            header { class: "flex flex-wrap items-center justify-between gap-2 border-b border-border/60 bg-card/60 px-3 py-1.5 text-xs",
                div { class: "flex min-w-0 items-center gap-2",
                    span { class: "rounded border border-border/60 bg-foreground/[0.04] px-1.5 py-0.5 text-[10px] font-medium text-muted-foreground", "PDF" }
                    span { class: "max-w-64 truncate font-medium text-foreground", title: "{display_path}", "{filename}" }
                }
                div { class: "flex shrink-0 items-center gap-1.5",
                    button {
                        r#type: "button",
                        class: "flex h-6 w-6 items-center justify-center rounded border border-border/60 text-muted-foreground hover:bg-foreground/[0.05] hover:text-foreground disabled:opacity-40",
                        disabled: page <= 1,
                        aria_label: translate("pdf-prev-page"),
                        onclick: move |_| {
                            let target = page.saturating_sub(1).max(1);
                            let _ = send(&PageLocationRequest {
                                fragment: format!("page={target}"),
                            });
                        },
                        LineIconView { icon: LineIcon::ChevronLeft, class: "size-3.5".to_string() }
                    }
                    span { class: "min-w-14 text-center font-mono text-[11px] tabular-nums text-muted-foreground",
                        {format!("p. {page}")}
                    }
                    button {
                        r#type: "button",
                        class: "flex h-6 w-6 items-center justify-center rounded border border-border/60 text-muted-foreground hover:bg-foreground/[0.05] hover:text-foreground",
                        aria_label: translate("pdf-next-page"),
                        onclick: move |_| {
                            let target = page.saturating_add(1);
                            let _ = send(&PageLocationRequest {
                                fragment: format!("page={target}"),
                            });
                        },
                        LineIconView { icon: LineIcon::ChevronRight, class: "size-3.5".to_string() }
                    }
                    button {
                        r#type: "button",
                        class: "inline-flex h-6 items-center gap-1 rounded border border-border/70 bg-background px-2 text-[11px] font-medium text-foreground hover:bg-foreground/[0.06]",
                        title: translate("pdf-copy-citation-hint"),
                        onclick: move |_| {
                            let encoded_path: String =
                                url::form_urlencoded::byte_serialize(cite_abs.as_bytes()).collect();
                            let anchor = format!(
                                "[{cite_name} p.{page}](vmux://pdf/?path={encoded_path}#page={page})"
                            );
                            let encoded =
                                serde_json::to_string(&anchor).unwrap_or_else(|_| "\"\"".to_string());
                            let _ = dioxus::document::eval(&format!(
                                "navigator.clipboard && navigator.clipboard.writeText({encoded})"
                            ));
                        },
                        LineIconView {
                            icon: LineIcon::Copy,
                            class: "size-3".to_string(),
                        }
                        span {
                            {translate("pdf-copy-citation")}
                        }
                    }
                    button {
                        r#type: "button",
                        class: "inline-flex h-6 items-center rounded border border-border/60 px-2 text-[11px] text-muted-foreground hover:bg-foreground/[0.05] hover:text-foreground",
                        title: "{abs}",
                        onclick: move |_| {
                            let _ = send(&FileOpenExternalRequest { path: open_abs.clone() });
                        },
                        {translate("editor-open-externally")}
                    }
                }
            }
            iframe {
                key: "{iframe_src}",
                src: "{iframe_src}",
                title: "{filename}",
                referrerpolicy: "no-referrer",
                class: "min-h-0 w-full flex-1 border-0 bg-background",
            }
        }
    }
}

#[component]
pub(super) fn NoteExternalLink(href: String, inlines: Vec<NoteInline>) -> Element {
    let parsed = url::Url::parse(&href).ok();
    let is_pdf_cite = parsed
        .as_ref()
        .is_some_and(|url| url.scheme() == "vmux" && url.host_str() == Some("pdf"));
    let safe_timestamp_href = vmux_markdown::MarkdownUrl(&href)
        .sanitize_link()
        .filter(|safe| {
            url::Url::parse(safe).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
        });
    let is_timestamp = safe_timestamp_href.as_ref().is_some_and(|safe| {
        let lower = safe.to_ascii_lowercase();
        let has_time_param =
            lower.contains("#t=") || lower.contains("?t=") || lower.contains("&t=");
        has_time_param
            && inlines.iter().any(|node| match node {
                NoteInline::Text(text) | NoteInline::Code(text) => {
                    let parts: Vec<&str> = text.trim().split(':').collect();
                    (parts.len() == 2 || parts.len() == 3)
                        && parts.iter().all(|part| {
                            !part.is_empty() && part.chars().all(|c| c.is_ascii_digit())
                        })
                }
                _ => false,
            })
    });
    if is_pdf_cite || is_timestamp {
        let target_url = if is_pdf_cite {
            href.clone()
        } else {
            safe_timestamp_href.unwrap_or_default().to_string()
        };
        let icon = if is_pdf_cite {
            LineIcon::BookOpen
        } else {
            LineIcon::Play
        };
        return rsx! {
            button {
                r#type: "button",
                title: "{target_url}",
                class: "mx-0.5 inline-flex cursor-pointer items-center gap-1 rounded-full border border-border/70 bg-foreground/[0.05] px-2 py-0.5 align-baseline font-mono text-[11px] tabular-nums text-foreground transition-colors hover:bg-foreground/[0.10]",
                onmousedown: move |event: Event<MouseData>| event.stop_propagation(),
                onclick: move |event: Event<MouseData>| {
                    event.stop_propagation();
                    let _ = send(&OpenRequest {
                        value: target_url.clone(),
                        open: None,
                    });
                },
                LineIconView { icon, class: "size-3 shrink-0".to_string() }
                NoteInlines { inlines }
            }
        };
    }
    if let Some(safe_href) = vmux_markdown::MarkdownUrl(&href).sanitize_link() {
        rsx! {
            a {
                href: "{safe_href}",
                class: "text-foreground underline decoration-foreground/30 underline-offset-[3px] transition-colors hover:decoration-foreground",
                NoteInlines { inlines }
            }
        }
    } else {
        rsx! {
            span { class: "text-muted-foreground", NoteInlines { inlines } }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[test]
    fn renders_timestamp_and_pdf_citation_links_as_interactive_pills() {
        let mut dom = VirtualDom::new_with_props(
            NoteExternalLink,
            NoteExternalLinkProps {
                href: "https://lecture.example.org/watch?v=1&t=255".into(),
                inlines: vec![NoteInline::Text("04:15".into())],
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("<button"));
        assert!(html.contains("04:15"));

        let mut pdf_dom = VirtualDom::new_with_props(
            NoteExternalLink,
            NoteExternalLinkProps {
                href: "vmux://pdf/?path=%2Fdocs%2Fpaper.pdf#page=4".into(),
                inlines: vec![NoteInline::Text("paper.pdf p.4".into())],
            },
        );
        pdf_dom.rebuild_in_place();
        let pdf_html = dioxus_ssr::render(&pdf_dom);
        assert!(pdf_html.contains("<button"));
        assert!(pdf_html.contains("paper.pdf p.4"));

        let mut evil_dom = VirtualDom::new_with_props(
            NoteExternalLink,
            NoteExternalLinkProps {
                href: "javascript:alert(1)?t=10".into(),
                inlines: vec![NoteInline::Text("00:10".into())],
            },
        );
        evil_dom.rebuild_in_place();
        let evil_html = dioxus_ssr::render(&evil_dom);
        assert!(!evil_html.contains("<button"));
        assert!(!evil_html.contains("javascript:"));
    }
}
