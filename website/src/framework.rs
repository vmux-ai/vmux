use dioxus::prelude::*;

use crate::Route;
use crate::markdown;
use crate::site::{GITHUB_URL, SiteFooter, SiteNav};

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
        section { class: "border-b border-border",
            div { class: "mx-auto max-w-6xl px-6 pb-14 pt-16 sm:pb-16 sm:pt-24",
                p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                    "Vmux Framework · Rust · Bevy ECS 0.20 · MIT / Apache-2.0"
                }
                h1 { class: "mt-4 max-w-4xl text-4xl font-semibold tracking-[-0.03em] text-text sm:text-6xl",
                    "Pure-Rust application framework for desktop, web, TUI, and services."
                }
                p { class: "mt-5 max-w-2xl text-base leading-relaxed text-text-muted sm:text-lg",
                    "Compose typed Bevy ECS plugins with Dioxus + native WebViews (`wry`), Tailwind CSS, declarative menus, persistence, and wake-driven async runners—with zero Chromium dependencies unless you opt in."
                }
                div { class: "mt-8 flex flex-wrap items-center gap-3 text-sm",
                    Link {
                        class: "rounded-md bg-accent px-5 py-2.5 font-medium text-bg no-underline transition-colors hover:bg-accent-hover",
                        to: Route::DocPage { slug: "framework-quickstart".into() },
                        "Quickstart"
                    }
                    Link {
                        class: "rounded-md border border-border-strong px-5 py-2.5 font-medium text-text no-underline transition-colors hover:border-text-muted",
                        to: Route::DocPage { slug: "framework-examples".into() },
                        "42 runnable examples"
                    }
                    a {
                        class: "px-3 py-2 text-text-muted no-underline transition-colors hover:text-text",
                        href: GITHUB_URL,
                        target: "_blank",
                        rel: "noopener noreferrer",
                        "Source on GitHub →"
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
                    div { class: "mb-3 flex items-center justify-between font-mono text-xs text-text-faint",
                        span { "01 / CLI" }
                        span { "desktop · web · tui · mobile · service" }
                    }
                    pre { class: "overflow-x-auto rounded-md border border-border bg-code-bg p-4",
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
                    div { class: "mb-3 flex items-center justify-between font-mono text-xs text-text-faint",
                        span { "02 / src/main.rs" }
                        span { "vmux_sdk (MIT OR Apache-2.0)" }
                    }
                    pre { class: "overflow-x-auto rounded-md border border-border bg-code-bg p-4",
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
                div { class: "mt-8 overflow-x-auto rounded-lg border border-border",
                    table { class: "w-full border-collapse text-left text-sm",
                        thead { class: "border-b border-border bg-surface text-xs font-medium text-text-muted",
                            tr {
                                th { class: "px-4 py-3", "Layer" }
                                th { class: "px-4 py-3", "License" }
                                th { class: "px-4 py-3", "Scope" }
                            }
                        }
                        tbody { class: "divide-y divide-border text-text-muted",
                            tr {
                                td { class: "px-4 py-3 font-mono text-xs text-text", "crates/sdk/* (vmux_sdk)" }
                                td { class: "px-4 py-3 font-mono text-xs text-text", "MIT OR Apache-2.0" }
                                td { class: "px-4 py-3", "36 publishable crates: ECS vocabulary, async tasks, HTTP/QUIC servers, SSR web pages, Wry/Dioxus pages, native windows, relaunch & macOS glass, tray, capture, updater, mobile nav & QR scanner, UI kit, Git, LSP, and TUI DOM." }
                            }
                            tr {
                                td { class: "px-4 py-3 font-mono text-xs text-text", "crates/feature/* & crates/product/*" }
                                td { class: "px-4 py-3 font-mono text-xs text-text", "GPL-3.0-or-later" }
                                td { class: "px-4 py-3", "Vmux Browser + Agent + Harness capabilities: Chromium/CEF browser, ACP agents, remote host/client, native editor, terminal, MCP server, layout, and Linux VM." }
                            }
                            tr {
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
                class: "group grid gap-2 py-4 no-underline transition-colors hover:bg-surface/60 sm:grid-cols-[3rem_14rem_1fr_auto] sm:items-baseline sm:gap-6 sm:px-3",
                to: Route::DocPage { slug },
                span { class: "font-mono text-xs text-text-faint", "{number}" }
                span { class: "text-sm font-medium text-text group-hover:text-link", "{title}" }
                span { class: "text-sm text-text-muted", "{description}" }
                span { class: "hidden text-sm text-text-faint group-hover:text-link sm:inline", "→" }
            }
        }
    }
}
