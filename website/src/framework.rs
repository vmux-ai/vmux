use dioxus::prelude::*;

use crate::Route;
use crate::hooks::use_section_spy;
use crate::i18n::t;
use crate::icons::DocIcon;
use crate::markdown;
use crate::site::{CopyButton, GITHUB_URL, SiteFooter, SiteNav};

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
}

const CURATED_EXAMPLES: &[CuratedExample] = &[
    CuratedExample {
        target: "Desktop",
        name: "desktop_counter",
        summary_key: "dx-ex-desktop",
    },
    CuratedExample {
        target: "Web",
        name: "web",
        summary_key: "dx-ex-web",
    },
    CuratedExample {
        target: "TUI",
        name: "tui",
        summary_key: "dx-ex-tui",
    },
    CuratedExample {
        target: "Service",
        name: "service",
        summary_key: "dx-ex-service",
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
                            Link {
                                class: "vmux-primary-action action-spring inline-flex items-center gap-2 rounded-full px-5 py-2.5 text-sm font-medium no-underline hover:-translate-y-0.5 active:translate-y-0 active:scale-[0.97]",
                                to: Route::DocPage { slug: "framework-quickstart".into() },
                                "{t(\"dx-quickstart\")} →"
                            }
                            Link {
                                class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                to: Route::DocPage { slug: "framework-reference".into() },
                                "{t(\"dx-reference\")}"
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
                                                "group flex items-center gap-2 rounded-r-md border-l-2 border-primary bg-[linear-gradient(110deg,color-mix(in_oklab,var(--primary-action-start)_18%,transparent),color-mix(in_oklab,var(--primary-action-middle)_18%,transparent),color-mix(in_oklab,var(--primary-action-end)_18%,transparent))] py-1.5 pl-2.5 pr-2 text-sm font-medium text-text no-underline"
                                            } else {
                                                "group flex items-center gap-2 rounded-r-md border-l-2 border-transparent py-1.5 pl-2.5 pr-2 text-sm text-text-muted no-underline hover:border-border-strong hover:bg-surface/70 hover:text-text"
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
                        section { id: "quickstart", "data-framework": "quickstart", class: "scroll-mt-24 py-12 sm:py-16",
                            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                                "Create, run, and bundle in 3 commands"
                            }
                            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                                "Scaffold a Desktop, Web, TUI, Mobile, or Service app on one Bevy ECS + Dioxus core with automatic Tailwind builds and hot reload."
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
                            DocLinks {
                                links: vec![
                                    ("Framework quickstart".to_string(), "framework-quickstart".to_string()),
                                    ("Windows & pages".to_string(), "framework-windows-and-pages".to_string()),
                                ],
                            }
                        }

                        section { id: "state-and-events", "data-framework": "state-and-events", class: "scroll-mt-24 py-12 sm:py-16",
                            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                                "Typed UiState & UiEvent — zero IPC glue"
                            }
                            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                                "Keep state in Bevy ECS entities, project typed snapshots to Dioxus views, and send explicit events back to ECS observers."
                            }
                            div { class: "mt-5",
                                CodeBlock {
                                    label: "src/counter.rs".to_string(),
                                    lang: "rust".to_string(),
                                    code: IPC_CONTRACT_CODE.to_string(),
                                    toast: "Code copied".to_string(),
                                }
                            }
                            DocLinks {
                                links: vec![
                                    ("Core concepts".to_string(), "framework-core-concepts".to_string()),
                                    ("Testing & plugins".to_string(), "framework-testing-and-plugins".to_string()),
                                ],
                            }
                        }

                        section { id: "extend-vmux", "data-framework": "extend-vmux", class: "scroll-mt-24 py-12 sm:py-16",
                            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                                "Extend Vmux with feature.ron"
                            }
                            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                                "Declare slash workflows, browser toolbar actions, pages, settings, and MCP tools in one typed manifest."
                            }
                            div { class: "mt-5",
                                CodeBlock {
                                    label: "crates/product/feature/my_feature/src/feature.ron".to_string(),
                                    lang: "rust".to_string(),
                                    code: FEATURE_RON_CODE.to_string(),
                                    toast: "Manifest copied".to_string(),
                                }
                            }
                            DocLinks {
                                links: vec![
                                    ("Feature development".to_string(), "feature-development".to_string()),
                                    ("Architecture".to_string(), "architecture".to_string()),
                                ],
                            }
                        }

                        section { id: "examples", "data-framework": "examples", class: "scroll-mt-24 py-12 sm:py-16",
                            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                                "Run working examples in one command"
                            }
                            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                                "Test Desktop, Web, TUI, and Service targets straight from the CLI before adapting them."
                            }
                            div { class: "mt-5 grid gap-4 sm:grid-cols-2",
                                for example in CURATED_EXAMPLES {
                                    ExampleCard {
                                        target: example.target.to_string(),
                                        name: example.name.to_string(),
                                        summary: t(example.summary_key).to_string(),
                                    }
                                }
                            }
                            DocLinks {
                                links: vec![
                                    ("Examples catalog".to_string(), "framework-examples".to_string()),
                                    ("Crates reference".to_string(), "framework-reference".to_string()),
                                ],
                            }
                        }

                        section { id: "licensing", "data-framework": "licensing", class: "scroll-mt-24 py-12 sm:py-16",
                            h2 { class: "text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                                "Permissive SDK. Open-source app."
                            }
                            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                                "Every crate under crates/sdk/ is dual-licensed MIT OR Apache-2.0 with CI-enforced zero GPL dependencies."
                            }
                            div { class: "mt-5 overflow-hidden rounded-xl border border-border bg-surface/40",
                                div { class: "divide-y divide-border",
                                    div { class: "p-5",
                                        div { class: "flex items-center justify-between gap-2",
                                            span { class: "font-mono text-xs font-semibold text-text", "crates/sdk/*" }
                                            span { class: "rounded-full border border-border-strong bg-surface px-2.5 py-0.5 font-mono text-[11px] text-text",
                                                "MIT OR Apache-2.0"
                                            }
                                        }
                                        p { class: "mt-2 text-xs leading-relaxed text-text-muted sm:text-sm",
                                            "{t(\"dx-license-sdk\")}"
                                        }
                                    }
                                    div { class: "p-5",
                                        div { class: "flex items-center justify-between gap-2",
                                            span { class: "font-mono text-xs font-semibold text-text", "Vmux App & Features" }
                                            span { class: "rounded-full border border-border bg-surface/60 px-2.5 py-0.5 font-mono text-[11px] text-text-muted",
                                                "GPL-3.0-or-later"
                                            }
                                        }
                                        p { class: "mt-2 text-xs leading-relaxed text-text-muted sm:text-sm",
                                            "{t(\"dx-license-product\")}"
                                        }
                                    }
                                }
                            }
                            div { class: "mt-6 flex flex-wrap items-center gap-3",
                                a {
                                    class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                    href: GITHUB_URL,
                                    target: "_blank",
                                    rel: "noopener noreferrer",
                                    "{t(\"nav-github\")} →"
                                }
                            }
                        }
                    }
                }
            }
            SiteFooter {}
        }
    }
}

#[component]
fn CodeBlock(label: String, lang: String, code: String, toast: String) -> Element {
    let highlighted = markdown::highlight_code(&lang, &code);
    rsx! {
        div { class: "overflow-hidden rounded-xl border border-border-strong bg-code-bg",
            div { class: "flex items-center justify-between border-b border-border bg-surface/60 px-4 py-2 font-mono text-xs text-text-faint",
                span { "{label}" }
                CopyButton { text: code, toast_message: toast }
            }
            pre { class: "overflow-x-auto p-4",
                code {
                    class: "font-mono text-xs leading-relaxed sm:text-sm",
                    dangerous_inner_html: "{highlighted}",
                }
            }
        }
    }
}

#[component]
fn ExampleCard(target: String, name: String, summary: String) -> Element {
    let command = format!("vmux example {name}");
    rsx! {
        div { class: "flex flex-col justify-between gap-3 rounded-xl border border-border bg-surface/50 p-4",
            div {
                span { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
                    "{target}"
                }
                p { class: "mt-1 font-mono text-sm font-semibold text-text", "{name}" }
                p { class: "mt-1 text-xs leading-relaxed text-text-muted", "{summary}" }
            }
            div { class: "flex items-center justify-between gap-2 rounded-lg border border-border bg-code-bg px-2.5 py-1.5 font-mono text-[11px] text-text-muted",
                code { class: "truncate text-text", "{command}" }
                CopyButton {
                    text: command,
                    toast_message: format!("Copied vmux example {name}"),
                }
            }
        }
    }
}

#[component]
fn DocLinks(links: Vec<(String, String)>) -> Element {
    rsx! {
        div { class: "mt-4 flex flex-wrap gap-x-5 gap-y-2 text-sm",
            for (label, target) in links {
                Link {
                    class: "action-spring group inline-flex items-center gap-1.5 font-medium text-link no-underline hover:text-link-hover active:scale-[0.98]",
                    to: Route::DocPage { slug: target.clone() },
                    DocIcon { slug: target }
                    "{label}"
                    span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                }
            }
        }
    }
}
