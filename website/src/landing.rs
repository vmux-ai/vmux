use dioxus::prelude::*;

use crate::Route;
use crate::hooks::use_scroll_parallax;
use crate::icons::DocIcon;
use crate::markdown;
use crate::site::{CopyButton, DownloadButton, InstallCommand, SiteFooter, SiteNav};

const CLI_SNIPPET: &str =
    "vmux new my_app --template desktop\ncd my_app && vmux serve\nvmux bundle --platform macos";

struct Pillar {
    index: &'static str,
    label: &'static str,
    title: &'static str,
    body: &'static str,
    steps: [(&'static str, &'static str); 3],
    links: &'static [(&'static str, &'static str)],
}

const PILLARS: &[Pillar] = &[
    Pillar {
        index: "01",
        label: "Browser",
        title: "A real Chromium browser built for side-by-side work",
        body: "Open live web pages, compare sources, keep bookmarks and reusable notes, and let agents see the exact pages on screen—from travel and research to localhost previews.",
        steps: [
            (
                "Open live sites",
                "Browse, split panes, and keep independent per-pane history.",
            ),
            (
                "Share page context",
                "Agents inspect the exact Chromium view you are looking at.",
            ),
            (
                "Keep what matters",
                "Save sources to Bookmarks and reusable summaries to Knowledge.",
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
        steps: [
            (
                "Prompt any ACP agent",
                "Pick the right assistant per Session or Project with zero vendor lock-in.",
            ),
            (
                "Approve tool calls",
                "Review sensitive actions explicitly before they run.",
            ),
            (
                "Steer live results",
                "Follow edits, diffs, and browser pages side by side in real time.",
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
        title: "Tools built around your work—starting with code",
        body: "A harness gives you and your agent the real tools for the job. Programming comes first—editor, terminal, Git, and Docker VMs—on an open workspace built to expand to video creators, photographers, office work, home cooking, travel planning, and whatever people need.",
        steps: [
            (
                "Programming first",
                "Native Code editor, Git diffs, local terminals, and built-in Docker VMs ready today.",
            ),
            (
                "Everyday & creative tasks",
                "Notes, bookmarks, trip & hotel planning, shopping comparisons, and recipes right beside the live web.",
            ),
            (
                "Built to expand",
                "An open plugin harness designed to grow for video editors, photographers, office workflows, and custom tools.",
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

const HARNESS_DOMAINS: &[(&str, bool)] = &[
    ("Programming", true),
    ("Travel & Hotels", true),
    ("Home Cooking", true),
    ("Shopping & Research", true),
    ("Video Creators", false),
    ("Photographers", false),
    ("Office Work", false),
    ("+ Whatever you need", false),
];

const ACP_AGENTS: &[(&str, &str)] = &[
    ("Claude", "claude-color.svg"),
    ("Codex", "codex-color.svg"),
    ("Gemini", "gemini-color.svg"),
    ("Mistral", "mistral-color.svg"),
    ("GitHub Copilot", "githubcopilot.svg"),
    ("OpenCode", "opencode.svg"),
    ("Goose", "goose.svg"),
    ("Cline", "cline.svg"),
    ("Cursor", "cursor.svg"),
    ("Amp", "amp-color.svg"),
    ("Kiro", "kiro-color.svg"),
    ("Ollama", "ollama.svg"),
];

#[component]
pub fn Landing() -> Element {
    use_scroll_parallax();

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                Hero {}
                Capabilities {}
                UseCases {}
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
                "data-parallax": "0.14",
                class: "parallax-layer pointer-events-none absolute inset-x-0 top-0 mx-auto h-[28rem] max-w-[52rem] -translate-y-1/4",
                div { class: "ambient-glow animate-glow-pulse h-full w-full" }
            }
            div { class: "relative z-10 mx-auto max-w-6xl px-6 pb-20 pt-12 sm:pb-28 sm:pt-20",
                p { class: "animate-fade-up inline-flex items-center gap-2 rounded-full border border-border bg-surface/70 px-3 py-1 font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint backdrop-blur-sm",
                    span { class: "h-1.5 w-1.5 rounded-full bg-link" }
                    "Browser + Agent + Harness · Open Source · Rust · macOS 13+"
                }
                h1 { class: "animate-fade-up stagger-1 mt-5 max-w-4xl text-4xl font-semibold tracking-[-0.03em] text-text sm:text-6xl",
                    "Browser + Agent + Harness."
                }
                p { class: "animate-fade-up stagger-2 mt-5 max-w-2xl text-base leading-relaxed text-text-muted sm:text-lg",
                    "One open-source Rust workspace uniting a Chromium browser, any ACP agent, and a harness built around your task—starting with programming today, and growing to video creators, photographers, office work, home cooking, travel & hotel planning, and whatever people need."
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
        figure {
            id: "demo",
            class: "animate-fade-up stagger-4 mt-12 scroll-mt-24",
            div {
                "data-parallax": "-0.04",
                class: "parallax-layer",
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
            }
            figcaption { class: "mt-3 text-xs text-text-faint",
                "Recorded directly in Vmux. Open pages, split panes, review diffs, and steer agents in the same window."
            }
        }
    }
}

#[component]
fn Capabilities() -> Element {
    rsx! {
        section { class: "relative overflow-hidden border-b border-border",
            div { class: "mx-auto max-w-6xl px-6 py-20 sm:py-28",
                div {
                    "data-reveal": "true",
                    class: "scroll-reveal max-w-2xl",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-link",
                        "Three layers in one workspace"
                    }
                    h2 { class: "mt-3 text-3xl font-semibold tracking-[-0.02em] text-text sm:text-4xl",
                        "Browser, Agent, and Harness—working together."
                    }
                }
                div { class: "mt-16 divide-y divide-border/80 sm:mt-20",
                    for pillar in PILLARS {
                        PillarBand {
                            index: pillar.index.to_string(),
                            label: pillar.label.to_string(),
                            title: pillar.title.to_string(),
                            body: pillar.body.to_string(),
                            steps: pillar
                                .steps
                                .iter()
                                .map(|(head, detail)| (head.to_string(), detail.to_string()))
                                .collect(),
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
fn PillarBand(
    index: String,
    label: String,
    title: String,
    body: String,
    steps: Vec<(String, String)>,
    links: Vec<(String, String)>,
) -> Element {
    rsx! {
        article {
            "data-reveal": "true",
            class: "scroll-reveal grid gap-10 py-14 first:pt-0 last:pb-0 lg:grid-cols-[1fr_1.05fr] lg:items-center lg:gap-16 sm:py-20",
            div {
                "data-parallax": "-0.03",
                class: "parallax-layer",
                div { class: "inline-flex items-center gap-2.5 font-mono text-xs font-semibold uppercase tracking-[0.14em] text-link",
                    span { class: "h-1.5 w-1.5 rounded-full bg-link" }
                    "{index} / {label}"
                }
                h3 { class: "mt-4 text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                    "{title}"
                }
                p { class: "mt-4 text-base leading-relaxed text-text-muted",
                    "{body}"
                }
                if label == "Agent" {
                    AcpAgentLogos {}
                }
                div { class: "mt-7 flex flex-wrap gap-x-5 gap-y-2 text-sm",
                    for (text, slug) in links {
                        Link {
                            class: "action-spring group inline-flex items-center gap-1.5 font-medium text-link no-underline hover:text-link-hover active:scale-[0.98]",
                            to: Route::DocPage { slug },
                            "{text}"
                            span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                        }
                    }
                }
            }
            div {
                "data-parallax": "0.06",
                class: "parallax-layer",
                ol { class: "glass-card relative m-0 list-none space-y-6 rounded-2xl border border-border-strong/75 p-6 sm:p-8",
                    for (step_idx, (head, detail)) in steps.into_iter().enumerate() {
                        li { class: "group flex items-start gap-4",
                            span { class: "mt-0.5 flex h-7 w-7 shrink-0 items-center justify-center rounded-full border border-link/35 bg-link/10 font-mono text-xs font-semibold text-link transition-colors duration-200 group-hover:border-link/70 group-hover:bg-link/20",
                                "0{step_idx + 1}"
                            }
                            div {
                                p { class: "text-base font-medium text-text", "{head}" }
                                p { class: "mt-1 text-sm leading-relaxed text-text-muted", "{detail}" }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn AcpAgentLogos() -> Element {
    rsx! {
        div { class: "mt-6 flex flex-wrap items-center gap-2",
            for (name, icon) in ACP_AGENTS {
                span { class: "action-spring inline-flex items-center gap-2 rounded-full border border-border-strong/70 bg-surface/75 px-3 py-1.5 text-xs font-medium text-text backdrop-blur-sm hover:-translate-y-0.5 hover:border-link/50 hover:bg-surface",
                    img {
                        src: "/agents/{icon}",
                        alt: "{name} logo",
                        width: "16",
                        height: "16",
                        class: "h-4 w-4 shrink-0 rounded-[3px] object-contain",
                    }
                    "{name}"
                }
            }
            span { class: "inline-flex items-center rounded-full border border-dashed border-border-strong/70 bg-surface/35 px-3 py-1.5 text-xs text-text-muted",
                "+ any ACP agent"
            }
        }
    }
}

#[component]
fn UseCases() -> Element {
    rsx! {
        section { class: "border-b border-border",
            div {
                "data-reveal": "true",
                class: "scroll-reveal mx-auto max-w-6xl px-6 py-16 sm:py-24",
                div { class: "flex flex-col gap-2 sm:flex-row sm:items-end sm:justify-between",
                    div {
                        p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-link",
                            "Use cases"
                        }
                        h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                            "Built for real tasks—from everyday life to shipping code"
                        }
                    }
                    Link {
                        class: "action-spring group inline-flex items-center gap-1.5 text-sm text-link no-underline hover:text-link-hover active:scale-[0.98]",
                        to: Route::DocsIndex {},
                        "All documentation"
                        span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                    }
                }
                div { class: "mt-6 flex flex-wrap items-center gap-2",
                    span { class: "mr-1 inline-flex items-center gap-1.5 font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
                        span { class: "h-1.5 w-1.5 rounded-full bg-link" }
                        "Available today"
                    }
                    for (domain, available) in HARNESS_DOMAINS {
                        if *available {
                            span { class: "inline-flex items-center gap-1.5 rounded-full border border-border-strong/80 bg-surface/80 px-3 py-1 text-xs font-medium text-text",
                                span { class: "h-1.5 w-1.5 rounded-full bg-link" }
                                "{domain}"
                            }
                        } else {
                            span { class: "inline-flex items-center rounded-full border border-border/80 bg-surface/35 px-3 py-1 text-xs text-text-muted",
                                "{domain}"
                            }
                        }
                    }
                }
                div { class: "mt-8 divide-y divide-border border-y border-border",
                    UseCaseRow {
                        category: "Engineering",
                        title: "Fix a bug and open a PR",
                        summary: "Reproduce in the browser, edit files, run checks in Terminal, and review the diff before opening a pull request.",
                        slug: "make-a-pr",
                    }
                    UseCaseRow {
                        category: "Travel",
                        title: "Compare and book a flight",
                        summary: "Keep live airline pages, baggage rules, and total prices open side by side before checking out yourself.",
                        slug: "book-a-flight",
                    }
                    UseCaseRow {
                        category: "Research",
                        title: "Compare options before buying",
                        summary: "Track specs, reviews, and return policies across tabs and keep a concise shortlist in Knowledge.",
                        slug: "shopping",
                    }
                    UseCaseRow {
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
fn UseCaseRow(category: String, title: String, summary: String, slug: String) -> Element {
    rsx! {
        Link {
            class: "interactive-row group grid gap-2 py-5 no-underline hover:bg-surface/75 active:scale-[0.995] sm:grid-cols-[8.5rem_14.5rem_1fr_auto] sm:items-center sm:gap-6 sm:px-3 sm:hover:pl-5",
            to: Route::DocPage { slug: slug.clone() },
            span { class: "inline-flex items-center gap-2 font-mono text-xs text-text-faint transition-colors duration-200 group-hover:text-link",
                DocIcon { slug }
                "{category}"
            }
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
            div {
                "data-reveal": "true",
                class: "scroll-reveal mx-auto grid max-w-6xl gap-10 px-6 py-16 lg:grid-cols-2 lg:items-center sm:py-24",
                div {
                    "data-parallax": "-0.025",
                    class: "parallax-layer",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                        "Vmux Framework · Rust made easy · MIT / Apache-2.0"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "Build standalone Rust apps on the same core"
                    }
                    p { class: "mt-3 text-sm leading-relaxed text-text-muted sm:text-base",
                        "Rust made easy through ECS composition, clear conventions, and typed macros. Build cross-platform desktop, mobile, web, TUI, and HTTP/QUIC server applications on the MIT / Apache-2.0 SDK crates without shipping Chromium."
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
                div {
                    "data-parallax": "0.05",
                    class: "parallax-layer action-spring overflow-hidden rounded-xl border border-border bg-code-bg hover:border-border-strong hover:shadow-[0_12px_36px_rgba(0,0,0,0.45)]",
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
