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

#[derive(PartialEq)]
struct LiveWorkflow {
    slug: &'static str,
    icon_slug: &'static str,
    tags: &'static [&'static str],
    screenshot: &'static str,
    alt: &'static str,
    links: &'static [(&'static str, &'static str, &'static str)],
}

const LIVE_WORKFLOWS: &[LiveWorkflow] = &[
    LiveWorkflow {
        slug: "ios-simulator",
        icon_slug: "simulator",
        tags: &["ios", "simulator", "mobile", "mcp", "swift", "dioxus"],
        screenshot: "/screenshots/feature-simulator.png",
        alt: "Live iOS Simulator pane running inside Vmux beside editor and agent controls",
        links: &[
            ("iOS Simulator", "simulator", "/features#simulator"),
            ("Code & Git", "code-and-git", "/features#code-and-git"),
        ],
    },
    LiveWorkflow {
        slug: "multi-agent-review",
        icon_slug: "agents",
        tags: &[
            "agents", "claude", "codex", "gemini", "mistral", "review", "pr",
        ],
        screenshot: "/screenshots/workspace-overview.png",
        alt: "Parallel ACP agent Sessions reviewing code and diffs side by side in one Vmux Space",
        links: &[
            ("Agents", "agents", "/features#agents"),
            ("Code & Git", "code-and-git", "/features#code-and-git"),
        ],
    },
    LiveWorkflow {
        slug: "incident-triage",
        icon_slug: "containers",
        tags: &[
            "docker",
            "vm",
            "terminal",
            "logs",
            "incident",
            "triage",
            "knowledge",
        ],
        screenshot: "/screenshots/containers-vm.png",
        alt: "Local Linux VM containers, Terminal curl checks, and agent triage running in one Space",
        links: &[
            ("VM & Docker", "containers", "/features#terminal-vm"),
            ("Knowledge", "knowledge", "/features#knowledge"),
        ],
    },
];

fn workflow_matches_query(item: &LiveWorkflow, query: &str) -> bool {
    let needle = query.trim().to_ascii_lowercase();
    if needle.is_empty() {
        return true;
    }
    let title = t(&format!("uc-live-{}-title", item.slug)).to_ascii_lowercase();
    let lead = t(&format!("uc-live-{}-lead", item.slug)).to_ascii_lowercase();
    let prompt = t(&format!("uc-live-{}-prompt", item.slug)).to_ascii_lowercase();
    item.slug.contains(&needle)
        || title.contains(&needle)
        || lead.contains(&needle)
        || prompt.contains(&needle)
        || item.tags.iter().any(|tag| tag.contains(&needle))
}

#[component]
pub fn UseCases() -> Element {
    let data = demos::catalog();
    let media_base = data.effective_media_base_url().to_string();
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

    let search_text = query();
    let current_slug = active_slug();
    let visible: Vec<&'static DemoEntry> = ordered
        .into_iter()
        .filter(|item| item.matches_query(&search_text))
        .collect();
    let visible_live: Vec<&'static LiveWorkflow> = LIVE_WORKFLOWS
        .iter()
        .filter(|item| workflow_matches_query(item, &search_text))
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
                        div { class: "mt-6 max-w-xs",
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

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    aside { class: "hidden lg:block lg:border-r lg:border-border lg:pr-6",
                        nav {
                            aria_label: "Use case categories",
                            class: "scrollbar-hidden sticky top-20 max-h-[calc(100vh-5rem)] overflow-y-auto py-10",
                            for group in DemoGroup::ALL {
                                div { class: "mb-6 last:mb-0",
                                    p { class: "mb-2 px-3 font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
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
                                                        if !query().is_empty() {
                                                            query.set(String::new());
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
                            div { class: "mb-6 last:mb-0",
                                p { class: "mb-2 px-3 font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                                    "{t(\"uc-group-deep-dives\")}"
                                }
                                ul { class: "space-y-0.5",
                                    for item in LIVE_WORKFLOWS {
                                        li {
                                            a {
                                                class: if current_slug == item.slug {
                                                    SIDEBAR_LINK_ACTIVE
                                                } else {
                                                    SIDEBAR_LINK_IDLE
                                                },
                                                href: "#{item.slug}",
                                                onclick: move |_| {
                                                    active_slug.set(item.slug.to_string());
                                                    if !query().is_empty() {
                                                        query.set(String::new());
                                                    }
                                                },
                                                DocIcon { slug: item.icon_slug.to_string() }
                                                span { class: "truncate",
                                                    {t(&format!("uc-live-{}-short", item.slug))}
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "divide-y divide-border",
                        if visible.is_empty() && visible_live.is_empty() {
                            div { class: "py-16 text-center",
                                p { class: "text-sm text-text-muted",
                                    "{t(\"uc-no-matches\")} “{search_text}”"
                                }
                                button {
                                    r#type: "button",
                                    class: "mt-4 rounded-full border border-border-strong bg-surface px-4 py-1.5 text-xs font-medium text-text hover:bg-surface-hover",
                                    onclick: move |_| query.set(String::new()),
                                    "{t(\"uc-reset-filters\")}"
                                }
                            }
                        } else {
                            for case in visible {
                                CaseSection {
                                    key: "{case.slug}",
                                    entry: case,
                                    media_base_url: media_base.clone(),
                                }
                            }
                            for workflow in visible_live {
                                LiveWorkflowSection {
                                    key: "{workflow.slug}",
                                    item: workflow,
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
fn LiveWorkflowSection(item: &'static LiveWorkflow) -> Element {
    let title = t(&format!("uc-live-{}-title", item.slug));
    let lead = t(&format!("uc-live-{}-lead", item.slug));
    let prompt = t(&format!("uc-live-{}-prompt", item.slug));
    rsx! {
        section { id: "{item.slug}", "data-use-case": "{item.slug}", class: "scroll-mt-24 py-10 sm:py-12",
            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "{title}"
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                "{lead}"
            }

            div { class: "group relative mt-5 rounded-2xl border border-border-strong bg-code-bg px-5 py-4",
                div { class: "flex items-center justify-between gap-3",
                    span { class: "inline-flex items-center gap-1.5 font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
                        DocIcon { slug: "start-page".to_string() }
                        "{t(\"uc-prompt-label\")}"
                    }
                    div { class: "flex shrink-0 items-center gap-2",
                        CopyButton {
                            text: prompt.to_string(),
                            toast_message: t("toast-prompt-copied").to_string(),
                        }
                        TryInVmuxButton { url: run_prompt_deep_link(prompt), hover_only: true }
                    }
                }
                p { class: "mt-2.5 font-mono text-xs leading-relaxed text-text sm:text-sm",
                    "“{prompt}”"
                }
            }

            div { class: "mt-5 grid gap-6 lg:grid-cols-[minmax(0,1fr)_18.5rem] lg:items-start",
                div { class: "media-stage media-stage-developers",
                    div { class: "media-window",
                        img {
                            src: "{item.screenshot}",
                            alt: "{item.alt}",
                            loading: "lazy",
                            class: "block h-auto w-full",
                        }
                    }
                }
                ol { class: "m-0 flex list-none flex-col border-l border-border",
                    for idx in 1..=3 {
                        li { class: "-ml-px flex items-baseline gap-3 border-l-2 border-transparent py-2.5 pl-4 pr-2",
                            span { class: "shrink-0 font-mono text-[11px] text-text-faint", "0{idx}" }
                            div { class: "min-w-0 flex-1",
                                p { class: "text-sm font-medium text-text",
                                    {t(&format!("uc-live-{}-s{idx}-head", item.slug))}
                                }
                                p { class: "pt-1 text-xs leading-relaxed text-text-muted",
                                    {t(&format!("uc-live-{}-s{idx}-detail", item.slug))}
                                }
                            }
                        }
                    }
                }
            }

            div { class: "mt-3 flex flex-wrap gap-x-4 gap-y-1.5 text-xs",
                for (label, icon, href) in item.links {
                    a {
                        class: "action-spring group inline-flex items-center gap-1.5 text-text-muted no-underline transition-colors hover:text-text active:scale-[0.98]",
                        href: "{href}",
                        span { class: "text-text-faint transition-colors group-hover:text-text-muted",
                            DocIcon { slug: (*icon).to_string() }
                        }
                        {t_or(&format!("cap-{icon}"), label)}
                        span { class: "inline-block text-text-faint transition-transform duration-200 group-hover:translate-x-0.5 group-hover:text-text-muted", "→" }
                    }
                }
            }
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
                        TryInVmuxButton { url: run_prompt_deep_link(&prompt), hover_only: true }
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
