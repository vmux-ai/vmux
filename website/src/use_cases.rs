use dioxus::prelude::*;

use crate::Route;
use crate::demos::{self, DemoEntry, DemoGroup};
use crate::hooks::use_section_spy;
use crate::i18n::{t, t_or};
use crate::icons::DocIcon;
use crate::site::{
    CopyButton, DownloadButton, SIDEBAR_LINK_ACTIVE, SIDEBAR_LINK_IDLE, SiteFooter, SiteNav,
    TryInVmuxButton, run_prompt_deep_link,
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
fn CaseSection(entry: &'static DemoEntry, media_base_url: String) -> Element {
    let title = t_or(&format!("demo-{}-title", entry.slug), &entry.title);
    let lead = t_or(&format!("demo-{}-lead", entry.slug), &entry.lead);
    let prompt = t_or(&format!("demo-{}-prompt", entry.slug), &entry.prompt);
    rsx! {
        section { id: "{entry.slug}", "data-use-case": "{entry.slug}", class: "scroll-mt-24 py-10 sm:py-12",
            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "{title}"
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                "{lead}"
            }

            div { class: "group relative mt-5 rounded-2xl border border-border-strong bg-code-bg px-5 py-4",
                div { class: "flex items-center justify-between gap-3",
                    div { class: "flex flex-wrap items-center gap-2",
                        span { class: "inline-flex items-center gap-1.5 font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
                            DocIcon { slug: "start-page".to_string() }
                            "{t(\"uc-prompt-label\")}"
                        }
                        if let Some(agent_name) = entry.agent.as_deref() {
                            span { class: "rounded-full border border-border bg-surface/80 px-2 py-0.5 font-mono text-[10px] font-medium text-text-muted",
                                "{agent_name}"
                            }
                        }
                    }
                    div { class: "flex shrink-0 items-center gap-2",
                        CopyButton {
                            text: prompt.clone(),
                            toast_message: t("toast-prompt-copied").to_string(),
                        }
                        TryInVmuxButton { url: run_prompt_deep_link(&prompt) }
                    }
                }
                p { class: "mt-2.5 font-mono text-xs leading-relaxed text-text sm:text-sm",
                    "“{prompt}”"
                }
            }

            div { class: "mt-5",
                ChapterVideoPlayer {
                    entry,
                    media_base_url,
                    always_mounted: false,
                    side_chapters: true,
                }
            }

            div { class: "mt-3 flex flex-wrap gap-x-4 gap-y-1.5 text-xs",
                for link in &entry.links {
                    a {
                        class: "action-spring group inline-flex items-center gap-1.5 text-text-muted no-underline transition-colors hover:text-text active:scale-[0.98]",
                        href: "{link.href}",
                        span { class: "text-text-faint transition-colors group-hover:text-text-muted",
                            DocIcon { slug: link.icon.clone() }
                        }
                        {t_or(&format!("cap-{}", link.icon), &link.label)}
                        span { class: "inline-block text-text-faint transition-transform duration-200 group-hover:translate-x-0.5 group-hover:text-text-muted", "→" }
                    }
                }
            }
        }
    }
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
