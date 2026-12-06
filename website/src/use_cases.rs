use dioxus::prelude::*;
use dioxus_primitives::toast::{ToastOptions, use_toast};

use crate::Route;
use crate::demos::{self, DemoEntry, DemoGroup};
use crate::hooks::{open_vmux_deep_link, use_section_spy};
use crate::i18n::{t, t_or};
use crate::icons::DocIcon;
use crate::site::{
    CopyButton, DownloadButton, SIDEBAR_LINK_ACTIVE, SIDEBAR_LINK_IDLE, SiteFooter, SiteNav,
};
use crate::video_player::ChapterVideoPlayer;

#[component]
pub fn UseCases() -> Element {
    let data = demos::catalog();
    let media_base = data.effective_media_base_url().to_string();
    let mut filter = use_signal(|| Option::<DemoGroup>::None);
    let mut query = use_signal(String::new);
    let ordered: Vec<&'static DemoEntry> = DemoGroup::ALL
        .iter()
        .flat_map(|group| {
            data.use_cases
                .iter()
                .filter(move |item| item.group == *group)
        })
        .collect();
    let first_slug = ordered
        .first()
        .map(|item| item.slug.clone())
        .unwrap_or_default();
    let mut active_slug = use_signal(|| first_slug);
    use_section_spy("[data-use-case]", active_slug);

    let selected = filter();
    let search_text = query();
    let current_slug = active_slug();
    let visible: Vec<&'static DemoEntry> = ordered
        .into_iter()
        .filter(|item| selected.is_none_or(|group| item.group == group))
        .filter(|item| item.matches_query(&search_text))
        .collect();

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                section { class: "border-b border-border",
                    div { class: "mx-auto max-w-6xl px-6 pb-12 pt-14 sm:pb-14 sm:pt-18",
                        p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                            "{t(\"uc-kicker\")}"
                        }
                        h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                            "{t(\"uc-title\")}"
                        }
                        p { class: "mt-4 max-w-2xl text-base leading-relaxed text-text-muted",
                            "{t(\"uc-subtitle\")}"
                        }
                        div { class: "mt-7 flex flex-wrap items-center justify-between gap-3",
                            div { class: "flex flex-wrap items-center gap-2",
                                button {
                                    r#type: "button",
                                    class: if selected.is_none() {
                                        "cursor-pointer rounded-full border border-border-strong bg-text/[0.08] px-3.5 py-1.5 text-xs font-medium text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 sm:text-sm"
                                    } else {
                                        "cursor-pointer rounded-full border border-border bg-surface/60 px-3.5 py-1.5 text-xs font-medium text-text-muted hover:border-border-strong hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 sm:text-sm"
                                    },
                                    onclick: move |_| filter.set(None),
                                    "{t(\"uc-all\")} ({data.use_cases.len()})"
                                }
                                for group in DemoGroup::ALL {
                                    button {
                                        r#type: "button",
                                        class: if selected == Some(*group) {
                                            "cursor-pointer rounded-full border border-border-strong bg-text/[0.08] px-3.5 py-1.5 text-xs font-medium text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 sm:text-sm"
                                        } else {
                                            "cursor-pointer rounded-full border border-border bg-surface/60 px-3.5 py-1.5 text-xs font-medium text-text-muted hover:border-border-strong hover:text-text focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 sm:text-sm"
                                        },
                                        onclick: move |_| filter.set(Some(*group)),
                                        "{t(group.label())}"
                                    }
                                }
                            }
                            div { class: "relative w-full sm:w-72",
                                input {
                                    r#type: "search",
                                    aria_label: "{t(\"uc-search-placeholder\")}",
                                    placeholder: "{t(\"uc-search-placeholder\")}",
                                    value: "{search_text}",
                                    class: "w-full rounded-full border border-border bg-surface/70 px-4 py-1.5 text-xs text-text placeholder:text-text-faint focus:border-border-strong focus:outline-none sm:text-sm",
                                    oninput: move |event| query.set(event.value()),
                                }
                            }
                        }
                    }
                }

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    aside { class: "hidden lg:block lg:border-r lg:border-border lg:pr-6",
                        nav {
                            aria_label: "Use case categories",
                            class: "scrollbar-hidden sticky top-20 max-h-[calc(100vh-5rem)] overflow-y-auto py-10",
                            for group in DemoGroup::ALL {
                                div { class: "mb-6 last:mb-0",
                                    button {
                                        r#type: "button",
                                        class: if selected == Some(*group) {
                                            "mb-2 flex w-full cursor-pointer items-center justify-between px-3 text-left font-mono text-[11px] uppercase tracking-[0.14em] text-text focus:outline-none"
                                        } else {
                                            "mb-2 flex w-full cursor-pointer items-center justify-between px-3 text-left font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint hover:text-text focus:outline-none"
                                        },
                                        onclick: move |_| {
                                            if filter() == Some(*group) {
                                                filter.set(None);
                                            } else {
                                                filter.set(Some(*group));
                                            }
                                        },
                                        "{t(group.label())}"
                                    }
                                    ul { class: "space-y-0.5",
                                        for case in data.use_cases.iter().filter(|item| item.group == *group) {
                                            li {
                                                a {
                                                    class: if current_slug == case.slug {
                                                        SIDEBAR_LINK_ACTIVE
                                                    } else {
                                                        SIDEBAR_LINK_IDLE
                                                    },
                                                    href: "#{case.slug}",
                                                    onclick: move |_| {
                                                        active_slug.set(case.slug.clone());
                                                        if filter().is_some_and(|active| active != case.group) {
                                                            filter.set(None);
                                                        }
                                                    },
                                                    DocIcon { slug: case.icon_slug.clone() }
                                                    span { class: "truncate",
                                                        {t_or(
                                                            &format!("demo-{}-short", case.slug),
                                                            &t_or(&format!("demo-{}-title", case.slug), &case.title),
                                                        )}
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "divide-y divide-border",
                        if visible.is_empty() {
                            div { class: "py-16 text-center",
                                p { class: "text-sm text-text-muted",
                                    "{t(\"uc-no-matches\")} “{search_text}”"
                                }
                                button {
                                    r#type: "button",
                                    class: "mt-4 rounded-full border border-border-strong bg-surface px-4 py-1.5 text-xs font-medium text-text hover:bg-surface-hover",
                                    onclick: move |_| {
                                        filter.set(None);
                                        query.set(String::new());
                                    },
                                    "{t(\"uc-reset-filters\")}"
                                }
                            }
                        } else {
                            for case in visible {
                                CaseSection {
                                    entry: case,
                                    media_base_url: media_base.clone(),
                                    on_tag_click: move |tag: String| query.set(tag),
                                }
                            }
                        }
                    }
                }
                ClosingCta {}
            }
            SiteFooter {}
        }
    }
}

#[component]
fn CaseSection(
    entry: &'static DemoEntry,
    media_base_url: String,
    on_tag_click: EventHandler<String>,
) -> Element {
    let title = t_or(&format!("demo-{}-title", entry.slug), &entry.title);
    let lead = t_or(&format!("demo-{}-lead", entry.slug), &entry.lead);
    let prompt = t_or(&format!("demo-{}-prompt", entry.slug), &entry.prompt);
    rsx! {
        section { id: "{entry.slug}", "data-use-case": "{entry.slug}", class: "scroll-mt-24 py-12 sm:py-16",
            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "{title}"
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                "{lead}"
            }

            div { class: "mt-3 flex flex-wrap items-center gap-1.5",
                for tag in &entry.tags {
                    {
                        let value = tag.clone();
                        rsx! {
                            button {
                                r#type: "button",
                                class: "rounded-full border border-border bg-surface/50 px-2.5 py-0.5 font-mono text-[10px] text-text-faint hover:border-border-strong hover:text-text",
                                onclick: move |_| on_tag_click.call(value.clone()),
                                "#{tag}"
                            }
                        }
                    }
                }
            }

            div { class: "group relative mt-5 rounded-xl border border-border-strong bg-code-bg px-4 py-3",
                p { class: "font-mono text-xs leading-relaxed text-text sm:text-sm",
                    "“{prompt}”"
                }
                div { class: "pointer-events-none absolute bottom-2.5 right-2.5 flex items-center gap-2 rounded-full bg-code-bg/90 p-0.5 opacity-0 backdrop-blur-md transition-opacity duration-150 group-hover:pointer-events-auto group-hover:opacity-100 group-focus-within:pointer-events-auto group-focus-within:opacity-100",
                    CopyButton {
                        text: prompt.clone(),
                        toast_message: t("toast-prompt-copied").to_string(),
                    }
                    TryInVmuxButton { prompt }
                }
            }

            div { class: "mt-6",
                ChapterVideoPlayer {
                    entry,
                    media_base_url,
                    always_mounted: false,
                    side_chapters: true,
                }
            }

            div { class: "mt-4 flex flex-wrap gap-x-5 gap-y-2 text-sm",
                for link in &entry.links {
                    a {
                        class: "action-spring group inline-flex items-center gap-1.5 font-medium text-link no-underline hover:text-link-hover active:scale-[0.98]",
                        href: "{link.href}",
                        DocIcon { slug: link.icon.clone() }
                        {t_or(&format!("cap-{}", link.icon), &link.label)}
                        span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                    }
                }
            }
        }
    }
}

#[component]
fn TryInVmuxButton(prompt: String) -> Element {
    let toast = use_toast();
    let deep_link = format!("vmux://run?prompt={}", percent_encode(&prompt));
    rsx! {
        button {
            r#type: "button",
            class: "vmux-primary-action action-spring inline-flex shrink-0 cursor-pointer items-center gap-1 rounded-full px-3 py-1 font-sans text-xs font-medium hover:-translate-y-0.5 focus:outline-none focus-visible:ring-1 focus-visible:ring-text/50 active:translate-y-0 active:scale-[0.96]",
            onclick: move |_| {
                if !open_vmux_deep_link(&deep_link) {
                    toast.info(
                        t("toast-opening-vmux-title").to_string(),
                        ToastOptions::new().description(t("toast-opening-vmux-desc")),
                    );
                }
            },
            "{t(\"uc-try-in-vmux\")} →"
        }
    }
}

fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    for byte in input.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            out.push(byte as char);
        } else {
            out.push('%');
            let digits = b"0123456789ABCDEF";
            out.push(digits[(byte >> 4) as usize] as char);
            out.push(digits[(byte & 0x0f) as usize] as char);
        }
    }
    out
}

#[component]
fn ClosingCta() -> Element {
    rsx! {
        section { class: "border-t border-border",
            div { class: "mx-auto flex max-w-6xl flex-col gap-6 px-6 py-16 sm:flex-row sm:items-center sm:justify-between sm:py-20",
                div { class: "max-w-xl",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                        "{t(\"uc-closing-kicker\")}"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "{t(\"uc-closing-title\")}"
                    }
                }
                div { class: "flex flex-wrap items-center gap-3",
                    DownloadButton {}
                    Link {
                        class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                        to: Route::FeaturesPage {},
                        "{t(\"nav-features\")} →"
                    }
                }
            }
        }
    }
}
