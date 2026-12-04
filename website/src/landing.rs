use dioxus::prelude::*;

use crate::Route;
use crate::markdown;
use crate::site::{DownloadButton, InstallCommand, SiteFooter, SiteNav};

const CLI_SNIPPET: &str =
    "vmux new my_app --template desktop\ncd my_app && vmux serve\nvmux bundle --platform macos";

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
        section { class: "border-b border-border",
            div { class: "mx-auto max-w-6xl px-6 pb-16 pt-16 sm:pb-24 sm:pt-24",
                p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                    "Browser + Agent + Harness · Open Source · Rust · macOS 13+"
                }
                h1 { class: "mt-4 max-w-4xl text-4xl font-semibold tracking-[-0.03em] text-text sm:text-6xl",
                    "Browser + Agent + Harness."
                }
                p { class: "mt-5 max-w-2xl text-base leading-relaxed text-text-muted sm:text-lg",
                    "One open-source Rust workspace uniting a Chromium browser, any ACP agent, and a native execution harness—editor, terminal, Git, knowledge, Docker VMs, and remote iPhone control."
                }
                div { class: "mt-8 flex flex-wrap items-center gap-3",
                    DownloadButton {}
                    InstallCommand {}
                    Link {
                        class: "px-3 py-2 text-sm text-text-muted no-underline transition-colors hover:text-text",
                        to: Route::DocsIndex {},
                        "Read docs →"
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
        figure { id: "demo", class: "mt-12 scroll-mt-20",
            div { class: "overflow-hidden rounded-lg border border-border bg-surface",
                div { class: "flex items-center justify-between border-b border-border px-4 py-2 font-mono text-xs text-text-faint",
                    span { "vmux · browser + agent + harness" }
                    span { "chromium · acp · editor · terminal" }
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
    rsx! {
        section { class: "border-b border-border",
            div { class: "mx-auto grid max-w-6xl divide-y divide-border md:grid-cols-3 md:divide-x md:divide-y-0",
                CapabilityColumn {
                    index: "01",
                    label: "Browser",
                    title: "A real Chromium browser built for side-by-side work",
                    body: "Open live web pages, compare sources, keep bookmarks and reusable notes, and let agents see the exact pages on screen—from travel and research to localhost previews.",
                    links: vec![
                        ("Browser".to_string(), "browser".to_string()),
                        ("Start with Vmux".to_string(), "getting-things-done".to_string()),
                        ("Bookmarks".to_string(), "bookmarks".to_string()),
                        ("Knowledge".to_string(), "knowledge".to_string()),
                    ],
                }
                CapabilityColumn {
                    index: "02",
                    label: "Agent",
                    title: "Bring any ACP agent without lock-in",
                    body: "Run Claude, Codex, Gemini, or custom ACP agents in persistent Sessions with explicit tool approvals, live browser context, and full visibility into every step.",
                    links: vec![
                        ("Agents".to_string(), "agents".to_string()),
                        ("Projects & Sessions".to_string(), "workspace".to_string()),
                        ("Layout".to_string(), "layout".to_string()),
                    ],
                }
                CapabilityColumn {
                    index: "03",
                    label: "Harness",
                    title: "The execution layer—IDE, terminal, Git, and VMs",
                    body: "Everything humans and agents need to turn context into finished work: native code editor, Git diffs, local terminals, Docker Linux VMs, and encrypted iPhone access.",
                    links: vec![
                        ("Code & Git".to_string(), "code-and-git".to_string()),
                        ("Terminal".to_string(), "terminal".to_string()),
                        ("VM & Docker".to_string(), "containers".to_string()),
                        ("Remote access".to_string(), "remote".to_string()),
                    ],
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
    links: Vec<(String, String)>,
) -> Element {
    rsx! {
        article { class: "flex flex-col justify-between p-6 sm:p-8",
            div {
                p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                    "{index} / {label}"
                }
                h2 { class: "mt-3 text-lg font-semibold tracking-tight text-text", "{title}" }
                p { class: "mt-2.5 text-sm leading-relaxed text-text-muted", "{body}" }
            }
            div { class: "mt-6 flex flex-wrap gap-x-4 gap-y-1.5 text-xs",
                for (text, slug) in links {
                    Link {
                        class: "text-link no-underline hover:text-link-hover hover:underline",
                        to: Route::DocPage { slug },
                        "{text}"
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
                        class: "text-sm text-link no-underline hover:text-link-hover",
                        to: Route::DocsIndex {},
                        "All documentation →"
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
            class: "group grid gap-2 py-5 no-underline transition-colors hover:bg-surface/60 sm:grid-cols-[8rem_14rem_1fr_auto] sm:items-baseline sm:gap-6 sm:px-3",
            to: Route::DocPage { slug },
            span { class: "font-mono text-xs text-text-faint", "{category}" }
            span { class: "text-sm font-medium text-text group-hover:text-link", "{title}" }
            span { class: "text-sm text-text-muted", "{summary}" }
            span { class: "hidden text-sm text-text-faint group-hover:text-link sm:inline", "→" }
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
                    div { class: "mt-6 flex flex-wrap gap-4 text-sm",
                        Link {
                            class: "rounded-md border border-border-strong px-4 py-2 font-medium text-text no-underline transition-colors hover:border-text-muted",
                            to: Route::FrameworkPage {},
                            "Explore framework"
                        }
                        Link {
                            class: "px-2 py-2 text-link no-underline hover:text-link-hover",
                            to: Route::DocPage { slug: "framework-quickstart".into() },
                            "Quickstart guide →"
                        }
                    }
                }
                div { class: "overflow-hidden rounded-lg border border-border bg-code-bg",
                    div { class: "flex items-center justify-between border-b border-border px-4 py-2 font-mono text-xs text-text-faint",
                        span { "terminal" }
                        span { "vmux_cli" }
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
