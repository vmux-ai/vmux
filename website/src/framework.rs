use dioxus::prelude::*;

use crate::hooks::use_section_spy;
use crate::i18n::t;
use crate::icons::DocIcon;
use crate::markdown;
use crate::site::{
    CopyButton, FRAMEWORK_DOCS_URL, GITHUB_URL, SIDEBAR_LINK_ACTIVE, SIDEBAR_LINK_IDLE, SiteFooter,
    SiteNav,
};

const CLI_QUICKSTART: &str =
    "vmux new my_app --template desktop\ncd my_app && vmux serve\nvmux bundle --platform macos";

const DESKTOP_APP_CODE: &str = r#"use dioxus::prelude::*;
use vmux_sdk::prelude::*;

#[component]
fn HomePage() -> Element {
    rsx! { main { h1 { "Hello from Vmux SDK" } } }
}

static HOME: Page = Page::pane("app://home/", HomePage)
    .titled("My App");

fn main() {
    App::new()
        .add_plugins(DefaultPlugins.set(WindowHostPlugin::new(
            WindowHostConfig::new("My App")
                .size(960, 640)
                .page(&HOME),
        )))
        .run();
}"#;

const IPC_CONTRACT_CODE: &str = r#"#[vmux_api::ui_state(Default)]
pub struct CounterUiState {
    pub count: i64,
}

#[vmux_api::ui_event]
pub struct IncrementRequest {
    pub delta: i64,
}

fn on_increment(
    trigger: On<UiInput<IncrementRequest>>,
    mut counter: Single<&mut Counter>,
) {
    counter.0 += trigger.event().event.delta;
}

#[component]
fn CounterView() -> Element {
    let state = use_ui_state::<CounterUiState>().state;
    rsx! {
        button {
            onclick: move |_| { let _ = send(&IncrementRequest { delta: 1 }); },
            "Count: {state().count}"
        }
    }
}"#;

const FEATURE_RON_CODE: &str = r#"(
    workflows: [
        (
            id: "page-note",
            command: "note",
            title: "Summarize page to Knowledge",
            prompt: "Analyze the active browser page and patch a concise Knowledge note with references.",
            tools: ["browser_read_page", "list_knowledge", "patch_knowledge"],
        ),
    ],
    tools: [
        (
            name: "my_tool",
            description: "Run a typed ECS command exposed over MCP.",
            input_schema: (type: Object),
        ),
    ],
)"#;

struct FrameworkSection {
    slug: &'static str,
    icon_slug: &'static str,
    title: &'static str,
}

const NAV_SECTIONS: &[FrameworkSection] = &[
    FrameworkSection {
        slug: "quickstart",
        icon_slug: "framework-quickstart",
        title: "Quickstart",
    },
    FrameworkSection {
        slug: "state-and-events",
        icon_slug: "framework-core-concepts",
        title: "UiState & UiEvent",
    },
    FrameworkSection {
        slug: "extend-vmux",
        icon_slug: "feature-development",
        title: "Extend Vmux",
    },
    FrameworkSection {
        slug: "examples",
        icon_slug: "framework-examples",
        title: "Runnable examples",
    },
    FrameworkSection {
        slug: "licensing",
        icon_slug: "knowledge",
        title: "MIT / Apache-2.0",
    },
];

struct CuratedExample {
    target: &'static str,
    name: &'static str,
    summary_key: &'static str,
    screenshot: &'static str,
    alt: &'static str,
}

const CURATED_EXAMPLES: &[CuratedExample] = &[
    CuratedExample {
        target: "Desktop",
        name: "desktop_counter",
        summary_key: "dx-ex-desktop",
        screenshot: "/screenshots/workspace-overview.png",
        alt: "Native macOS Desktop app built with Bevy ECS and Dioxus",
    },
    CuratedExample {
        target: "Web",
        name: "web",
        summary_key: "dx-ex-web",
        screenshot: "/screenshots/browser-shared.png",
        alt: "SSR and hydrated Web target rendered in Chromium",
    },
    CuratedExample {
        target: "TUI",
        name: "tui",
        summary_key: "dx-ex-tui",
        screenshot: "/screenshots/code-and-git.png",
        alt: "Terminal UI rendered through vmux_tui_dom alongside Rust source",
    },
    CuratedExample {
        target: "Service",
        name: "service",
        summary_key: "dx-ex-service",
        screenshot: "/screenshots/containers-vm.png",
        alt: "Headless Tokio and HTTP service daemon running beside container logs",
    },
];

#[component]
pub fn Framework() -> Element {
    let mut active_slug = use_signal(|| NAV_SECTIONS[0].slug.to_string());
    use_section_spy("[data-framework]", active_slug);
    let current_slug = active_slug();

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                section { class: "border-b border-border",
                    div { class: "mx-auto max-w-6xl px-6 pb-12 pt-14 sm:pb-14 sm:pt-18",
                        p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                            "{t(\"fw-kicker\")}"
                        }
                        h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                            "{t(\"fw-title\")}"
                        }
                        p { class: "mt-4 max-w-2xl text-base leading-relaxed text-text-muted",
                            "{t(\"fw-subtitle\")}"
                        }
                        div { class: "mt-7 flex flex-wrap items-center gap-3",
                            a {
                                class: "vmux-primary-action action-spring inline-flex items-center gap-2 rounded-full px-5 py-2.5 text-sm font-medium no-underline hover:-translate-y-0.5 active:translate-y-0 active:scale-[0.97]",
                                href: "#quickstart",
                                "{t(\"dx-quickstart\")} →"
                            }
                            a {
                                class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                href: "#examples",
                                "Runnable examples"
                            }
                            a {
                                class: "action-spring inline-flex items-center gap-1.5 px-2 py-2 text-sm text-link no-underline hover:text-link-hover",
                                href: FRAMEWORK_DOCS_URL,
                                target: "_blank",
                                rel: "noopener noreferrer",
                                "{t(\"dx-reference\")} ↗"
                            }
                        }
                    }
                }

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    aside { class: "hidden lg:block lg:border-r lg:border-border lg:pr-6",
                        nav {
                            aria_label: "Framework sections",
                            class: "scrollbar-hidden sticky top-20 max-h-[calc(100vh-5rem)] overflow-y-auto py-10",
                            ul { class: "space-y-0.5",
                                for item in NAV_SECTIONS {
                                    li {
                                        a {
                                            class: if current_slug == item.slug {
                                                SIDEBAR_LINK_ACTIVE
                                            } else {
                                                SIDEBAR_LINK_IDLE
                                            },
                                            href: "#{item.slug}",
                                            onclick: move |_| active_slug.set(item.slug.to_string()),
                                            DocIcon { slug: item.icon_slug.to_string() }
                                            span { class: "truncate", "{item.title}" }
                                        }
                                    }
                                }
                            }
                        }
                    }

                    div { class: "divide-y divide-border",
                        QuickstartSection {}
                        StateAndEventsSection {}
                        ExtendVmuxSection {}
                        ExamplesSection {}
                        LicensingSection {}
                    }
                }
            }
            SiteFooter {}
        }
    }
}

#[component]
fn QuickstartSection() -> Element {
    rsx! {
        section { id: "quickstart", "data-framework": "quickstart", class: "scroll-mt-24 py-12 sm:py-16",
            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "Create, run, and bundle in 3 commands"
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                "Scaffold a Desktop, Web, TUI, Mobile, or Service app on one Bevy ECS + Dioxus core with automatic Tailwind rebuilds and hot reload."
            }
            TutorialFigure {
                src: "/screenshots/usecase-make-a-pr.png",
                alt: "Rust source code, vmux serve terminal output, and live preview running side by side",
                caption: "Step 01-03: Edit Rust + Dioxus UI alongside live terminal output and instant app preview.",
            }
            div { class: "mt-5 grid gap-5",
                CodeBlock {
                    label: "Terminal".to_string(),
                    lang: "bash".to_string(),
                    code: CLI_QUICKSTART.to_string(),
                    toast: "Commands copied".to_string(),
                }
                CodeBlock {
                    label: "src/main.rs".to_string(),
                    lang: "rust".to_string(),
                    code: DESKTOP_APP_CODE.to_string(),
                    toast: "Code copied".to_string(),
                }
            }
        }
    }
}

#[component]
fn StateAndEventsSection() -> Element {
    rsx! {
        section { id: "state-and-events", "data-framework": "state-and-events", class: "scroll-mt-24 py-12 sm:py-16",
            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "Typed UiState & UiEvent — zero IPC glue"
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                "Store canonical state in Bevy ECS entities, project typed snapshots to Dioxus views, and dispatch explicit UiEvent payloads back to ECS observers."
            }
            TutorialFigure {
                src: "/screenshots/agents-approval.png",
                alt: "Typed ECS state projected into reactive Dioxus approval cards with explicit UiEvent actions",
                caption: "One-way UiState projection drives reactive UI controls; user clicks emit typed UiEvent requests back to ECS.",
            }
            div { class: "mt-5",
                CodeBlock {
                    label: "src/counter.rs".to_string(),
                    lang: "rust".to_string(),
                    code: IPC_CONTRACT_CODE.to_string(),
                    toast: "Code copied".to_string(),
                }
            }
        }
    }
}

#[component]
fn ExtendVmuxSection() -> Element {
    rsx! {
        section { id: "extend-vmux", "data-framework": "extend-vmux", class: "scroll-mt-24 py-12 sm:py-16",
            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "Extend Vmux with feature.ron plugins"
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                "Register custom pages, slash workflows, browser toolbar actions, and typed MCP tools declaratively inside feature.ron."
            }
            TutorialFigure {
                src: "/screenshots/browser-shared.png",
                alt: "Custom feature.ron workflow summarizing a live Chromium page into Knowledge",
                caption: "Declarative feature.ron workflows appear directly in the browser toolbar and slash command bar.",
            }
            div { class: "mt-5",
                CodeBlock {
                    label: "feature.ron".to_string(),
                    lang: "rust".to_string(),
                    code: FEATURE_RON_CODE.to_string(),
                    toast: "Manifest copied".to_string(),
                }
            }
        }
    }
}

#[component]
fn ExamplesSection() -> Element {
    rsx! {
        section { id: "examples", "data-framework": "examples", class: "scroll-mt-24 py-12 sm:py-16",
            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "{t(\"dx-examples-heading\")}"
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                "Run any cross-platform target directly from the repository with a single Cargo command."
            }
            div { class: "mt-6 grid gap-4 sm:grid-cols-2",
                for example in CURATED_EXAMPLES {
                    ExampleCard {
                        target: example.target,
                        name: example.name,
                        summary_key: example.summary_key,
                        screenshot: example.screenshot,
                        alt: example.alt,
                    }
                }
            }
        }
    }
}

#[component]
fn LicensingSection() -> Element {
    rsx! {
        section { id: "licensing", "data-framework": "licensing", class: "scroll-mt-24 py-12 sm:py-16",
            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                "{t(\"dx-license-kicker\")}"
            }
            div { class: "mt-5 grid gap-4 sm:grid-cols-2",
                div { class: "rounded-xl border border-border bg-surface/60 p-5",
                    p { class: "font-mono text-xs uppercase tracking-[0.12em] text-link",
                        "MIT OR Apache-2.0 · Framework SDK"
                    }
                    p { class: "mt-2 text-sm leading-relaxed text-text-muted",
                        "{t(\"dx-license-sdk\")}"
                    }
                }
                div { class: "rounded-xl border border-border bg-surface/60 p-5",
                    p { class: "font-mono text-xs uppercase tracking-[0.12em] text-text",
                        "GPL-3.0-or-later · Vmux Desktop App"
                    }
                    p { class: "mt-2 text-sm leading-relaxed text-text-muted",
                        "{t(\"dx-license-product\")}"
                    }
                }
            }
            div { class: "mt-5 flex flex-wrap gap-x-5 gap-y-2 text-sm",
                a {
                    class: "action-spring group inline-flex items-center gap-1.5 font-medium text-link no-underline hover:text-link-hover",
                    href: FRAMEWORK_DOCS_URL,
                    target: "_blank",
                    rel: "noopener noreferrer",
                    "SDK docs on GitHub ↗"
                }
                a {
                    class: "action-spring group inline-flex items-center gap-1.5 font-medium text-link no-underline hover:text-link-hover",
                    href: GITHUB_URL,
                    target: "_blank",
                    rel: "noopener noreferrer",
                    "{t(\"nav-github\")} ↗"
                }
            }
        }
    }
}

#[component]
fn TutorialFigure(src: &'static str, alt: &'static str, caption: &'static str) -> Element {
    rsx! {
        figure { class: "mt-5 overflow-hidden rounded-xl border border-border-strong bg-surface",
            img {
                src: "{src}",
                alt: "{alt}",
                loading: "lazy",
                class: "block h-auto w-full bg-bg",
            }
            figcaption { class: "border-t border-border px-4 py-2.5 text-xs text-text-muted",
                "{caption}"
            }
        }
    }
}

#[component]
fn ExampleCard(
    target: &'static str,
    name: &'static str,
    summary_key: &'static str,
    screenshot: &'static str,
    alt: &'static str,
) -> Element {
    let command = format!("cargo run -p vmux_examples --bin {name}");
    rsx! {
        div { class: "flex flex-col justify-between overflow-hidden rounded-xl border border-border bg-surface/60",
            img {
                src: "{screenshot}",
                alt: "{alt}",
                loading: "lazy",
                class: "block aspect-[16/10] w-full border-b border-border bg-bg object-cover",
            }
            div { class: "flex flex-1 flex-col justify-between gap-3 p-4",
                div {
                    div { class: "flex items-center justify-between gap-2",
                        span { class: "font-mono text-xs font-medium text-text", "{name}" }
                        span { class: "rounded-full border border-border px-2 py-0.5 font-mono text-[10px] uppercase tracking-[0.1em] text-text-faint",
                            "{target}"
                        }
                    }
                    p { class: "mt-1.5 text-xs leading-relaxed text-text-muted", "{t(summary_key)}" }
                }
                div { class: "flex items-center justify-between gap-2 rounded-lg border border-border bg-code-bg px-3 py-1.5",
                    code { class: "min-w-0 truncate font-mono text-[11px] text-text",
                        "{command}"
                    }
                    CopyButton {
                        text: command,
                        toast_message: "Example command copied".to_string(),
                    }
                }
            }
        }
    }
}

#[component]
fn CodeBlock(label: String, lang: String, code: String, toast: String) -> Element {
    let html = markdown::highlight_code(&lang, &code);
    rsx! {
        div { class: "group relative overflow-hidden rounded-xl border border-border bg-code-bg transition-colors duration-200 hover:border-border-strong",
            div { class: "flex items-center justify-between border-b border-border px-4 py-2 font-mono text-xs text-text-faint",
                span { "{label}" }
                CopyButton {
                    text: code,
                    toast_message: toast,
                }
            }
            pre { class: "overflow-x-auto p-4",
                code {
                    class: "font-mono text-xs leading-relaxed sm:text-sm",
                    dangerous_inner_html: "{html}",
                }
            }
        }
    }
}
