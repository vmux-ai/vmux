use dioxus::prelude::*;

use crate::Route;
use crate::markdown;
use crate::site::{CopyButton, DownloadButton, InstallCommand, SiteFooter, SiteNav};

const CLI_SNIPPET: &str =
    "vmux new my_app --template desktop\ncd my_app && vmux serve\nvmux bundle --platform macos";

struct Pillar {
    index: &'static str,
    label: &'static str,
    title: &'static str,
    body: &'static str,
    spotlight: &'static str,
    cta_label: &'static str,
    cta_slug: &'static str,
    steps: [(&'static str, &'static str); 3],
    links: &'static [(&'static str, &'static str)],
}

const PILLARS: &[Pillar] = &[
    Pillar {
        index: "01",
        label: "Browser",
        title: "A real Chromium browser built for side-by-side work",
        body: "Open live web pages, compare sources, keep bookmarks and reusable notes, and let agents see the exact pages on screen—from travel and research to localhost previews.",
        spotlight: "Shared live Chromium pages stay visible beside your Session so both you and the agent read the exact same source.",
        cta_label: "Explore Browser docs",
        cta_slug: "browser",
        steps: [
            (
                "Open live sites",
                "Browse, split panes, and keep per-pane history",
            ),
            (
                "Share page context",
                "Agents inspect the active Chromium view directly",
            ),
            (
                "Keep what matters",
                "Save sources to Bookmarks and summaries to Knowledge",
            ),
        ],
        links: &[
            ("Browser", "browser"),
            ("Start with Vmux", "getting-things-done"),
            ("Bookmarks", "bookmarks"),
            ("Knowledge", "knowledge"),
        ],
    },
    Pillar {
        index: "02",
        label: "Agent",
        title: "Bring any ACP agent without lock-in",
        body: "Run Claude, Codex, Gemini, or custom ACP agents in persistent Sessions with explicit tool approvals, live browser context, and full visibility into every step.",
        spotlight: "Every tool call flows through explicit approvals, and every edit, command, or lookup renders live in your workspace.",
        cta_label: "Explore Agents docs",
        cta_slug: "agents",
        steps: [
            (
                "Prompt any ACP agent",
                "Pick the right assistant per Session or Project",
            ),
            (
                "Approve tool calls",
                "Review sensitive capabilities before execution",
            ),
            (
                "Steer live results",
                "Follow edits, diffs, and pages in neighboring panes",
            ),
        ],
        links: &[
            ("Agents", "agents"),
            ("Projects & Sessions", "workspace"),
            ("Layout", "layout"),
        ],
    },
    Pillar {
        index: "03",
        label: "Harness",
        title: "The execution layer—IDE, terminal, Git, and VMs",
        body: "Everything humans and agents need to turn context into finished work: native code editor, Git diffs, local terminals, Docker Linux VMs, and encrypted iPhone access.",
        spotlight: "Go from browser reproduction to edited code, verified tests, isolated containers, and remote iPhone handoff in one runtime.",
        cta_label: "Explore Code & Git docs",
        cta_slug: "code-and-git",
        steps: [
            (
                "Edit & review Git",
                "Native Code editor paired with branch diffs and PRs",
            ),
            (
                "Run Terminal & VM",
                "Local shells plus built-in Apple Silicon Docker VM",
            ),
            (
                "Continue remotely",
                "Encrypted QUIC iPhone companion for live Sessions",
            ),
        ],
        links: &[
            ("Code & Git", "code-and-git"),
            ("Terminal", "terminal"),
            ("VM & Docker", "containers"),
            ("Remote access", "remote"),
        ],
    },
];

#[component]
pub fn Landing() -> Element {
    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                Hero {}
                Capabilities {}
                Workflows {}
                FrameworkSection {}
            }
            SiteFooter {}
        }
    }
}

#[component]
fn Hero() -> Element {
    rsx! {
        section { class: "relative overflow-hidden border-b border-border",
            div {
                aria_hidden: "true",
                class: "ambient-glow animate-glow-pulse pointer-events-none absolute inset-x-0 top-0 mx-auto h-[28rem] max-w-[52rem] -translate-y-1/4",
            }
            div { class: "relative z-10 mx-auto max-w-6xl px-6 pb-16 pt-12 sm:pb-24 sm:pt-20",
                p { class: "animate-fade-up inline-flex items-center gap-2 rounded-full border border-border bg-surface/70 px-3 py-1 font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint backdrop-blur-sm",
                    span { class: "h-1.5 w-1.5 rounded-full bg-link" }
                    "Browser + Agent + Harness · Open Source · Rust · macOS 13+"
                }
                h1 { class: "animate-fade-up stagger-1 mt-5 max-w-4xl text-4xl font-semibold tracking-[-0.03em] text-text sm:text-6xl",
                    "Browser + Agent + Harness."
                }
                p { class: "animate-fade-up stagger-2 mt-5 max-w-2xl text-base leading-relaxed text-text-muted sm:text-lg",
                    "One open-source Rust workspace uniting a Chromium browser, any ACP agent, and a native execution harness—editor, terminal, Git, knowledge, Docker VMs, and remote iPhone control."
                }
                div { class: "animate-fade-up stagger-3 mt-8 flex flex-wrap items-center gap-3",
                    DownloadButton {}
                    InstallCommand {}
                    Link {
                        class: "action-spring group inline-flex items-center gap-1.5 rounded-full px-3.5 py-2 text-sm text-text-muted no-underline hover:bg-white/[0.05] hover:text-text active:scale-[0.97]",
                        to: Route::DocsIndex {},
                        "Read docs"
                        span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                    }
                }
                DemoFrame {}
            }
        }
    }
}

#[component]
fn DemoFrame() -> Element {
    rsx! {
        figure { id: "demo", class: "animate-fade-up stagger-4 mt-12 scroll-mt-24",
            div { class: "action-spring overflow-hidden rounded-xl border border-border-strong/80 bg-surface/85 shadow-[0_20px_60px_rgba(0,0,0,0.45)] hover:border-border-strong hover:shadow-[0_24px_72px_rgba(0,0,0,0.6)]",
                div { class: "flex items-center justify-between border-b border-border px-4 py-2.5 font-mono text-xs text-text-faint",
                    div { class: "flex items-center gap-2",
                        span { class: "h-2 w-2 rounded-full bg-border-strong" }
                        span { class: "h-2 w-2 rounded-full bg-border-strong" }
                        span { class: "h-2 w-2 rounded-full bg-border-strong" }
                        span { class: "ml-1", "vmux · browser + agent + harness" }
                    }
                    span { class: "hidden sm:inline", "chromium · acp · editor · terminal" }
                }
                video {
                    class: "block h-auto w-full bg-black",
                    src: "/vmux-demo.mp4",
                    poster: "/vmux-demo.jpg",
                    controls: true,
                    muted: true,
                    r#loop: true,
                    playsinline: true,
                    preload: "metadata",
                    aria_label: "Vmux workspace demo showing Browser, Agent, and Harness",
                }
            }
            figcaption { class: "mt-3 text-xs text-text-faint",
                "Recorded directly in Vmux. Open pages, split panes, review diffs, and steer agents in the same window."
            }
        }
    }
}

#[component]
fn Capabilities() -> Element {
    let mut selected = use_signal(|| 0usize);
    let current = selected().min(PILLARS.len() - 1);
    let active_pillar = &PILLARS[current];

    rsx! {
        section { class: "border-b border-border",
            div { class: "mx-auto max-w-6xl px-6 py-16 sm:py-20",
                div { class: "flex flex-col gap-4 sm:flex-row sm:items-end sm:justify-between",
                    div {
                        p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                            "Three layers in one workspace"
                        }
                        h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                            "Inspect how Browser, Agent, and Harness connect"
                        }
                    }
                    div {
                        role: "tablist",
                        aria_label: "Vmux workspace pillars",
                        class: "inline-flex w-fit items-center gap-1 rounded-full border border-border bg-surface/80 p-1 backdrop-blur-sm",
                        for (idx, pillar) in PILLARS.iter().enumerate() {
                            button {
                                r#type: "button",
                                role: "tab",
                                aria_selected: "{current == idx}",
                                class: if current == idx {
                                    "action-spring rounded-full bg-white/[0.12] px-3.5 py-1.5 font-mono text-xs font-medium text-text shadow-[inset_0_1px_0_rgba(255,255,255,0.1)] active:scale-[0.97]"
                                } else {
                                    "action-spring rounded-full px-3.5 py-1.5 font-mono text-xs text-text-muted hover:bg-white/[0.05] hover:text-text active:scale-[0.97]"
                                },
                                onclick: move |_| selected.set(idx),
                                "{pillar.index} {pillar.label}"
                            }
                        }
                    }
                }
                PillarSpotlight {
                    key: "{current}",
                    index: active_pillar.index.to_string(),
                    label: active_pillar.label.to_string(),
                    spotlight: active_pillar.spotlight.to_string(),
                    cta_label: active_pillar.cta_label.to_string(),
                    cta_slug: active_pillar.cta_slug.to_string(),
                    steps: active_pillar
                        .steps
                        .iter()
                        .map(|(head, detail)| (head.to_string(), detail.to_string()))
                        .collect(),
                }
                div { class: "mt-6 grid gap-4 md:grid-cols-3",
                    for (idx, pillar) in PILLARS.iter().enumerate() {
                        CapabilityColumn {
                            index: pillar.index.to_string(),
                            label: pillar.label.to_string(),
                            title: pillar.title.to_string(),
                            body: pillar.body.to_string(),
                            active: current == idx,
                            on_select: move |_| selected.set(idx),
                            links: pillar
                                .links
                                .iter()
                                .map(|(text, slug)| (text.to_string(), slug.to_string()))
                                .collect(),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn PillarSpotlight(
    index: String,
    label: String,
    spotlight: String,
    cta_label: String,
    cta_slug: String,
    steps: Vec<(String, String)>,
) -> Element {
    rsx! {
        div { class: "animate-panel-reveal glass-card mt-8 rounded-2xl border border-border-strong/70 p-5 sm:p-6",
            div { class: "flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between",
                div { class: "flex items-center gap-3",
                    span { class: "rounded-full border border-link/40 bg-link/15 px-2.5 py-0.5 font-mono text-[11px] font-medium text-link",
                        "{index} / {label}"
                    }
                    p { class: "text-sm text-text-muted", "{spotlight}" }
                }
                Link {
                    class: "action-spring group inline-flex shrink-0 items-center gap-1.5 text-xs font-medium text-link no-underline hover:text-link-hover active:scale-[0.98]",
                    to: Route::DocPage { slug: cta_slug },
                    "{cta_label}"
                    span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                }
            }
            div { class: "mt-5 grid gap-3 sm:grid-cols-3",
                for (step_idx, (head, detail)) in steps.into_iter().enumerate() {
                    div { class: "relative rounded-xl border border-border bg-bg/70 px-4 py-3.5",
                        div { class: "flex items-center justify-between font-mono text-[11px] text-text-faint",
                            span { "0{step_idx + 1}" }
                            if step_idx < 2 {
                                span { class: "hidden text-link/80 sm:inline", "→" }
                            }
                        }
                        p { class: "mt-1.5 text-sm font-medium text-text", "{head}" }
                        p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{detail}" }
                    }
                }
            }
        }
    }
}

#[component]
fn CapabilityColumn(
    index: String,
    label: String,
    title: String,
    body: String,
    active: bool,
    on_select: EventHandler<()>,
    links: Vec<(String, String)>,
) -> Element {
    let card_class = if active {
        "action-spring group flex cursor-pointer flex-col justify-between rounded-2xl border border-link/45 bg-surface/90 p-6 shadow-[0_0_0_1px_rgba(96,165,250,0.2),0_16px_40px_rgba(0,0,0,0.4)] sm:p-7"
    } else {
        "action-spring group flex cursor-pointer flex-col justify-between rounded-2xl border border-border bg-surface/40 p-6 hover:-translate-y-0.5 hover:border-border-strong hover:bg-surface/75 active:translate-y-0 active:scale-[0.99] sm:p-7"
    };

    rsx! {
        article {
            class: "{card_class}",
            onclick: move |_| on_select.call(()),
            div {
                div { class: "flex items-center justify-between",
                    p { class: if active { "font-mono text-[11px] uppercase tracking-[0.14em] text-link" } else { "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint transition-colors group-hover:text-text-muted" },
                        "{index} / {label}"
                    }
                    span { class: if active { "h-2 w-2 rounded-full bg-link" } else { "h-2 w-2 rounded-full bg-border-strong transition-colors group-hover:bg-text-muted" } }
                }
                h3 { class: "mt-3 text-lg font-semibold tracking-tight text-text", "{title}" }
                p { class: "mt-2.5 text-sm leading-relaxed text-text-muted", "{body}" }
            }
            div { class: "mt-6 flex flex-wrap gap-x-4 gap-y-1.5 text-xs",
                for (text, slug) in links {
                    Link {
                        class: "group/link inline-flex items-center gap-1 text-link no-underline transition-colors duration-150 hover:text-link-hover hover:underline",
                        to: Route::DocPage { slug },
                        "{text}"
                        span { class: "inline-block text-[10px] opacity-70 transition-transform duration-150 group-hover/link:translate-x-0.5", "→" }
                    }
                }
            }
        }
    }
}

#[component]
fn Workflows() -> Element {
    rsx! {
        section { class: "border-b border-border",
            div { class: "mx-auto max-w-6xl px-6 py-16 sm:py-20",
                div { class: "flex flex-col gap-2 sm:flex-row sm:items-end sm:justify-between",
                    div {
                        p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                            "Guides in docs"
                        }
                        h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text",
                            "From personal tasks to shipping code"
                        }
                    }
                    Link {
                        class: "action-spring group inline-flex items-center gap-1.5 text-sm text-link no-underline hover:text-link-hover active:scale-[0.98]",
                        to: Route::DocsIndex {},
                        "All documentation"
                        span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                    }
                }
                div { class: "mt-8 divide-y divide-border border-y border-border",
                    WorkflowRow {
                        category: "Engineering",
                        title: "Fix a bug and open a PR",
                        summary: "Reproduce in the browser, edit files, run checks in Terminal, and review the diff before opening a pull request.",
                        slug: "make-a-pr",
                    }
                    WorkflowRow {
                        category: "Travel",
                        title: "Compare and book a flight",
                        summary: "Keep live airline pages, baggage rules, and total prices open side by side before checking out yourself.",
                        slug: "book-a-flight",
                    }
                    WorkflowRow {
                        category: "Research",
                        title: "Compare options before buying",
                        summary: "Track specs, reviews, and return policies across tabs and keep a concise shortlist in Knowledge.",
                        slug: "shopping",
                    }
                    WorkflowRow {
                        category: "Personal",
                        title: "Plan and cook dinner",
                        summary: "Adapt recipes to ingredients on hand, keep timers and substitutions in notes, and reuse what worked.",
                        slug: "cooking",
                    }
                }
            }
        }
    }
}

#[component]
fn WorkflowRow(category: String, title: String, summary: String, slug: String) -> Element {
    rsx! {
        Link {
            class: "interactive-row group grid gap-2 py-5 no-underline hover:bg-surface/75 active:scale-[0.995] sm:grid-cols-[8rem_14rem_1fr_auto] sm:items-baseline sm:gap-6 sm:px-3 sm:hover:pl-5",
            to: Route::DocPage { slug },
            span { class: "font-mono text-xs text-text-faint transition-colors duration-200 group-hover:text-text-muted", "{category}" }
            span { class: "text-sm font-medium text-text transition-colors duration-200 group-hover:text-link", "{title}" }
            span { class: "text-sm text-text-muted", "{summary}" }
            span { class: "hidden text-sm text-text-faint transition-all duration-200 group-hover:translate-x-1.5 group-hover:text-link sm:inline", "→" }
        }
    }
}

#[component]
fn FrameworkSection() -> Element {
    let cli_html = markdown::highlight_code("sh", CLI_SNIPPET);

    rsx! {
        section {
            div { class: "mx-auto grid max-w-6xl gap-10 px-6 py-16 lg:grid-cols-2 lg:items-center sm:py-20",
                div {
                    p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                        "Vmux Framework · MIT / Apache-2.0"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "Build standalone Rust apps on the same core"
                    }
                    p { class: "mt-3 text-sm leading-relaxed text-text-muted sm:text-base",
                        "The reusable SDK crates behind Vmux are dual-licensed under MIT and Apache-2.0. Compose Bevy ECS plugins with Dioxus + native WebViews, TUI, HTTP/QUIC services, or headless daemons without shipping Chromium."
                    }
                    div { class: "mt-6 flex flex-wrap items-center gap-4 text-sm",
                        Link {
                            class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2 font-medium text-text no-underline hover:-translate-y-0.5 hover:border-text-muted hover:bg-surface active:translate-y-0 active:scale-[0.97]",
                            to: Route::FrameworkPage {},
                            "Explore framework"
                        }
                        Link {
                            class: "action-spring group inline-flex items-center gap-1.5 px-2 py-2 text-link no-underline hover:text-link-hover active:scale-[0.98]",
                            to: Route::DocPage { slug: "framework-quickstart".into() },
                            "Quickstart guide"
                            span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                        }
                    }
                }
                div { class: "action-spring overflow-hidden rounded-xl border border-border bg-code-bg hover:border-border-strong hover:shadow-[0_12px_36px_rgba(0,0,0,0.45)]",
                    div { class: "flex items-center justify-between border-b border-border px-4 py-2 font-mono text-xs text-text-faint",
                        div { class: "flex items-center gap-3",
                            span { "terminal" }
                            span { class: "text-border-strong", "·" }
                            span { "vmux_cli" }
                        }
                        CopyButton {
                            text: CLI_SNIPPET.to_string(),
                            toast_message: "CLI commands copied".to_string(),
                        }
                    }
                    pre { class: "overflow-x-auto p-4",
                        code {
                            class: "font-mono text-xs leading-relaxed sm:text-sm",
                            dangerous_inner_html: "{cli_html}",
                        }
                    }
                }
            }
        }
    }
}
