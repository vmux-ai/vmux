use dioxus::prelude::*;

use crate::Route;
use crate::markdown;
use crate::site::{CopyButton, GITHUB_URL, SiteFooter, SiteNav};

const CLI_EXAMPLE: &str = "vmux new my_app --template desktop\ncd my_app\nvmux serve\nvmux bundle --platform macos\n\nvmux example --list\nvmux example desktop_counter";

const RUST_EXAMPLE: &str = "use dioxus::prelude::*;\nuse vmux_sdk::prelude::*;\n\n#[component]\nfn HomePage() -> Element {\n    rsx! { main { h1 { \"Hello from Vmux SDK\" } } }\n}\n\nstatic HOME: Page = Page::pane(\"app://home/\", HomePage)\n    .titled(\"My App\");\n\nfn main() {\n    App::new()\n        .add_plugins(DefaultPlugins.set(WindowHostPlugin::new(\n            WindowHostConfig::new(\"My App\")\n                .size(960, 640)\n                .page(&HOME),\n        )))\n        .run();\n}";

#[component]
pub fn Framework() -> Element {
    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                Hero {}
                CodeShowcase {}
                ArchitectureTable {}
                DocsIndex {}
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
                class: "ambient-glow animate-glow-pulse pointer-events-none absolute inset-x-0 top-0 mx-auto h-[24rem] max-w-[48rem] -translate-y-1/4",
            }
            div { class: "relative z-10 mx-auto max-w-6xl px-6 pb-14 pt-12 sm:pb-16 sm:pt-20",
                p { class: "animate-fade-up inline-flex items-center gap-2 rounded-full border border-border bg-surface/70 px-3 py-1 font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint backdrop-blur-sm",
                    span { class: "h-1.5 w-1.5 rounded-full bg-link" }
                    "Vmux Framework · Rust made easy · MIT / Apache-2.0"
                }
                h1 { class: "animate-fade-up stagger-1 mt-5 max-w-4xl text-4xl font-semibold tracking-[-0.03em] text-text sm:text-6xl",
                    "Cross-platform application framework."
                }
                p { class: "animate-fade-up stagger-2 mt-5 max-w-2xl text-base leading-relaxed text-text-muted sm:text-lg",
                    span { class: "font-medium text-text", "Rust made easy" }
                    "—through ECS composition, clear conventions, and typed macros. Build desktop, mobile, web, TUI, and server applications with Bevy ECS, Dioxus, native WebViews ("
                    code { class: "rounded bg-surface px-1.5 py-0.5 font-mono text-sm text-text", "wry" }
                    "), Tailwind CSS, declarative menus, persistence, and wake-driven async runners."
                }
                div { class: "animate-fade-up stagger-3 mt-8 flex flex-wrap items-center gap-3 text-sm",
                    Link {
                        class: "action-spring rounded-full bg-accent px-5 py-2.5 font-medium text-bg no-underline shadow-[0_2px_16px_rgba(244,244,245,0.14)] hover:-translate-y-0.5 hover:bg-accent-hover hover:shadow-[0_8px_28px_rgba(244,244,245,0.22)] active:translate-y-0 active:scale-[0.97]",
                        to: Route::DocPage { slug: "framework-quickstart".into() },
                        "Quickstart"
                    }
                    Link {
                        class: "action-spring rounded-full border border-border-strong bg-surface/60 px-5 py-2.5 font-medium text-text no-underline hover:-translate-y-0.5 hover:border-text-muted hover:bg-surface active:translate-y-0 active:scale-[0.97]",
                        to: Route::DocPage { slug: "framework-examples".into() },
                        "42 runnable examples"
                    }
                    a {
                        class: "action-spring group inline-flex items-center gap-1.5 rounded-full px-3.5 py-2 text-text-muted no-underline hover:bg-white/[0.05] hover:text-text active:scale-[0.97]",
                        href: GITHUB_URL,
                        target: "_blank",
                        rel: "noopener noreferrer",
                        "Source on GitHub"
                        span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                    }
                }
            }
        }
    }
}

#[component]
fn CodeShowcase() -> Element {
    let cli_html = markdown::highlight_code("sh", CLI_EXAMPLE);
    let rust_html = markdown::highlight_code("rust", RUST_EXAMPLE);

    rsx! {
        section { class: "border-b border-border",
            div { class: "mx-auto grid max-w-6xl divide-y divide-border lg:grid-cols-2 lg:divide-x lg:divide-y-0",
                div { class: "p-6 sm:p-8",
                    div { class: "mb-3 flex items-center justify-between gap-2 font-mono text-xs text-text-faint",
                        div { class: "flex items-center gap-2",
                            span { "01 / CLI" }
                            span { class: "hidden sm:inline", "· desktop · web · tui · mobile · service" }
                        }
                        CopyButton {
                            text: CLI_EXAMPLE.to_string(),
                            toast_message: "CLI commands copied".to_string(),
                        }
                    }
                    pre { class: "action-spring overflow-x-auto rounded-xl border border-border bg-code-bg p-4 hover:border-border-strong",
                        code {
                            class: "font-mono text-xs leading-relaxed sm:text-sm",
                            dangerous_inner_html: "{cli_html}",
                        }
                    }
                    p { class: "mt-4 text-sm text-text-muted",
                        "One CLI scaffolds projects, auto-compiles Tailwind CSS, reloads during development, runs any example, and bundles platform artifacts."
                    }
                }
                div { class: "p-6 sm:p-8",
                    div { class: "mb-3 flex items-center justify-between gap-2 font-mono text-xs text-text-faint",
                        div { class: "flex items-center gap-2",
                            span { "02 / src/main.rs" }
                            span { class: "hidden sm:inline", "· vmux_sdk (MIT OR Apache-2.0)" }
                        }
                        CopyButton {
                            text: RUST_EXAMPLE.to_string(),
                            toast_message: "Rust example copied".to_string(),
                        }
                    }
                    pre { class: "action-spring overflow-x-auto rounded-xl border border-border bg-code-bg p-4 hover:border-border-strong",
                        code {
                            class: "font-mono text-xs leading-relaxed sm:text-sm",
                            dangerous_inner_html: "{rust_html}",
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn ArchitectureTable() -> Element {
    rsx! {
        section { class: "border-b border-border",
            div { class: "mx-auto max-w-6xl px-6 py-16 sm:py-20",
                p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                    "Workspace layout & licensing"
                }
                h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text",
                    "Clear crate boundaries from SDK to product"
                }
                div { class: "mt-8 overflow-x-auto rounded-xl border border-border",
                    table { class: "w-full border-collapse text-left text-sm",
                        thead { class: "border-b border-border bg-surface text-xs font-medium text-text-muted",
                            tr {
                                th { class: "px-4 py-3", "Layer" }
                                th { class: "px-4 py-3", "License" }
                                th { class: "px-4 py-3", "Scope" }
                            }
                        }
                        tbody { class: "divide-y divide-border text-text-muted",
                            tr { class: "transition-colors duration-150 hover:bg-surface/40",
                                td { class: "px-4 py-3 font-mono text-xs text-text", "crates/sdk/* (vmux_sdk)" }
                                td { class: "px-4 py-3 font-mono text-xs text-text", "MIT OR Apache-2.0" }
                                td { class: "px-4 py-3", "36 publishable crates: ECS vocabulary, async tasks, HTTP/QUIC servers, SSR web pages, Wry/Dioxus pages, native windows, relaunch & macOS glass, tray, capture, updater, mobile nav & QR scanner, UI kit, Git, LSP, and TUI DOM." }
                            }
                            tr { class: "transition-colors duration-150 hover:bg-surface/40",
                                td { class: "px-4 py-3 font-mono text-xs text-text", "crates/feature/* & crates/product/*" }
                                td { class: "px-4 py-3 font-mono text-xs text-text", "GPL-3.0-or-later" }
                                td { class: "px-4 py-3", "Vmux Browser + Agent + Harness capabilities: Chromium/CEF browser, ACP agents, remote host/client, native editor, terminal, MCP server, layout, and Linux VM." }
                            }
                            tr { class: "transition-colors duration-150 hover:bg-surface/40",
                                td { class: "px-4 py-3 font-mono text-xs text-text", "crates/app/*" }
                                td { class: "px-4 py-3 font-mono text-xs text-text", "GPL-3.0-or-later" }
                                td { class: "px-4 py-3", "End-user binaries: vmux_desktop, vmux_cli, and vmux_mobile." }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn DocsIndex() -> Element {
    rsx! {
        section {
            div { class: "mx-auto max-w-6xl px-6 py-16 sm:py-20",
                p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                    "Documentation"
                }
                h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text",
                    "Read the framework guides"
                }
                ol { class: "mt-8 divide-y divide-border border-y border-border",
                    GuideLink { number: "01", title: "Framework overview", description: "CLI workflow, external SDK validation, and version pinning.", slug: "framework" }
                    GuideLink { number: "02", title: "Quickstart", description: "Scaffold with vmux new, serve locally, and write a typed desktop or headless app.", slug: "framework-quickstart" }
                    GuideLink { number: "03", title: "Examples catalog", description: "42 runnable Desktop, Web, TUI, Mobile, Service, feature, and primitive examples.", slug: "framework-examples" }
                    GuideLink { number: "04", title: "Core concepts", description: "The eight primitives, entity vocabulary, operation policies, async tasks, and autosave.", slug: "framework-core-concepts" }
                    GuideLink { number: "05", title: "Windows, pages, and menus", description: "WindowHostPlugin, PageHostPlugin, UiState/UiEvent IPC, native menus, and web hosting.", slug: "framework-windows-and-pages" }
                    GuideLink { number: "06", title: "Testing and plugin authoring", description: "Deterministic headless tests, feature.ron manifests, and isolated product namespaces.", slug: "framework-testing-and-plugins" }
                    GuideLink { number: "07", title: "Crates and macros reference", description: "Feature matrix, attribute macros, target support, and crates.io publish order.", slug: "framework-reference" }
                }
            }
        }
    }
}

#[component]
fn GuideLink(number: String, title: String, description: String, slug: String) -> Element {
    rsx! {
        li {
            Link {
                class: "interactive-row group grid gap-2 py-4 no-underline hover:bg-surface/75 active:scale-[0.995] sm:grid-cols-[3rem_14rem_1fr_auto] sm:items-baseline sm:gap-6 sm:px-3 sm:hover:pl-5",
                to: Route::DocPage { slug },
                span { class: "font-mono text-xs text-text-faint transition-colors duration-200 group-hover:text-text-muted", "{number}" }
                span { class: "text-sm font-medium text-text transition-colors duration-200 group-hover:text-link", "{title}" }
                span { class: "text-sm text-text-muted", "{description}" }
                span { class: "hidden text-sm text-text-faint transition-all duration-200 group-hover:translate-x-1.5 group-hover:text-link sm:inline", "→" }
            }
        }
    }
}
