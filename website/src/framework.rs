use dioxus::prelude::*;

use crate::Route;
use crate::markdown;
use crate::site::{CopyButton, GITHUB_URL, SiteFooter, SiteNav};

const CLI_EXAMPLE: &str = "vmux setup\nvmux new my_app --template desktop\ncd my_app && vmux serve\nvmux bundle --platform macos\n\nvmux example --list\nvmux example desktop_counter";

const RUST_EXAMPLE: &str = "use dioxus::prelude::*;\nuse vmux_sdk::prelude::*;\n\n#[component]\nfn HomePage() -> Element {\n    rsx! { main { h1 { \"Hello from Vmux SDK\" } } }\n}\n\nstatic HOME: Page = Page::pane(\"app://home/\", HomePage)\n    .titled(\"My App\");\n\nfn main() {\n    App::new()\n        .add_plugins(DefaultPlugins.set(WindowHostPlugin::new(\n            WindowHostConfig::new(\"My App\")\n                .size(960, 640)\n                .page(&HOME),\n        )))\n        .run();\n}";

struct IdeFeature {
    index: &'static str,
    title: &'static str,
    summary: &'static str,
    screenshot: &'static str,
    screenshot_alt: &'static str,
    link_label: &'static str,
    slug: &'static str,
}

const IDE_FEATURES: &[IdeFeature] = &[
    IdeFeature {
        index: "01",
        title: "Native Code editor & LSP",
        summary: "Syntax highlighting, inline Git diff gutters, LSP diagnostics and completions, Vim & Standard keymaps, Markdown Note mode, and file tree right beside your browser and agent.",
        screenshot: "/screenshots/code-and-git.png",
        screenshot_alt: "Vmux Code Editor showing syntax-highlighted Rust code beside Git status",
        link_label: "Code & Git",
        slug: "code-and-git",
    },
    IdeFeature {
        index: "02",
        title: "Git, worktrees & Terminal",
        summary: "Inspect branch and working-tree diffs, isolate tasks in managed Git worktrees, run local PTY terminals, and keep live previews, code, and test output side by side.",
        screenshot: "/screenshots/layout-panes.png",
        screenshot_alt: "Vmux Desktop split with live Chromium preview, Rust Code Editor, and Terminal",
        link_label: "Terminal",
        slug: "terminal",
    },
    IdeFeature {
        index: "03",
        title: "Built-in Linux VM & Docker",
        summary: "Native Apple Silicon Linux VM for Docker and Compose groups with automatic container discovery, one-click start/stop controls, and localhost port forwarding.",
        screenshot: "/screenshots/containers-vm.png",
        screenshot_alt: "Vmux Apple Silicon Linux VM and Docker container workspace",
        link_label: "VM & Docker",
        slug: "containers",
    },
];

const DX_CAPABILITIES: &[(&str, &str, &str)] = &[
    (
        "One-shot onboarding",
        "vmux setup creates your managed worktree, prepares dev tools, installs Git hooks, and runs vmux doctor in one interactive pass.",
        "getting-started",
    ),
    (
        "Any ACP agent + MCP",
        "Connect Claude, Codex, Gemini, or custom ACP agents with explicit tool approvals and a full MCP layout, terminal, and browser server.",
        "agents",
    ),
    (
        "ECS & policy guardrails",
        "Typed #[vmux_api] and #[vmux_page] contracts backed by vmux dx test ownership, driver-purity, and architecture checks.",
        "architecture",
    ),
    (
        "Single-binary DX CLI",
        "Scaffold with vmux new, hot-reload with vmux serve, auto-compile Tailwind CSS, and bundle native macOS, Linux, Windows, iOS, or web targets.",
        "framework-quickstart",
    ),
    (
        "42 runnable examples",
        "Explore working Desktop, Web, TUI, Mobile, Service, and UI primitive apps directly via vmux example <name>.",
        "framework-examples",
    ),
    (
        "Multi-surface SDK",
        "36 MIT / Apache-2.0 crates covering native windows, macOS liquid glass, tray, capture, updater, Git, LSP, and TUI DOM.",
        "framework-reference",
    ),
];

#[component]
pub fn Framework() -> Element {
    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                Hero {}
                DeveloperHarness {}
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
            div { class: "mx-auto max-w-6xl px-6 pb-14 pt-14 sm:pb-16 sm:pt-20",
                p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                    "Vmux DX & Framework · Native IDE · Rust made easy · MIT / Apache-2.0"
                }
                h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-6xl",
                    "Full IDE workflow. Cross-platform Rust framework."
                }
                p { class: "mt-5 max-w-2xl text-base leading-relaxed text-text-muted sm:text-lg",
                    span { class: "font-medium text-text", "Built for developers from day one." }
                    " Code editor with LSP, Git diffs, local terminals, Apple Silicon Docker VMs, and a composable ECS framework for desktop, mobile, web, TUI, and servers."
                }
                div { class: "mt-8 flex flex-wrap items-center gap-3 text-sm",
                    Link {
                        class: "vmux-primary-action action-spring rounded-full px-5 py-2.5 font-medium no-underline hover:-translate-y-0.5 active:translate-y-0 active:scale-[0.97]",
                        to: Route::DocPage { slug: "getting-started".into() },
                        "Get started"
                    }
                    Link {
                        class: "action-spring rounded-full border border-border-strong bg-surface/60 px-5 py-2.5 font-medium text-text no-underline hover:-translate-y-0.5 hover:border-text-muted hover:bg-surface active:translate-y-0 active:scale-[0.97]",
                        to: Route::DocPage { slug: "framework-quickstart".into() },
                        "Framework quickstart"
                    }
                    Link {
                        class: "action-spring rounded-full border border-border bg-surface/35 px-4 py-2.5 font-medium text-text-muted no-underline hover:-translate-y-0.5 hover:border-border-strong hover:text-text active:translate-y-0 active:scale-[0.97]",
                        to: Route::DocPage { slug: "framework-examples".into() },
                        "42 examples"
                    }
                    a {
                        class: "action-spring group inline-flex items-center gap-1.5 rounded-full px-3.5 py-2 text-text-muted no-underline hover:bg-white/[0.05] hover:text-text active:scale-[0.97]",
                        href: GITHUB_URL,
                        target: "_blank",
                        rel: "noopener noreferrer",
                        "GitHub"
                        span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                    }
                }
            }
        }
    }
}

#[component]
fn DeveloperHarness() -> Element {
    rsx! {
        section { class: "border-b border-border",
            div { class: "mx-auto max-w-6xl px-6 py-16 sm:py-20",
                div { class: "max-w-2xl",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.14em] text-text-faint",
                        "IDE & Developer Experience"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "Everything you need to code, test, and ship in one workspace"
                    }
                    p { class: "mt-3 text-sm leading-relaxed text-text-muted sm:text-base",
                        "Use Vmux itself as your daily IDE—or build your own native tools and apps on the same ECS core."
                    }
                }
                div { class: "mt-10 grid gap-6 lg:grid-cols-3",
                    for feature in IDE_FEATURES {
                        IdeFeatureCard {
                            index: feature.index.to_string(),
                            title: feature.title.to_string(),
                            summary: feature.summary.to_string(),
                            screenshot: feature.screenshot.to_string(),
                            screenshot_alt: feature.screenshot_alt.to_string(),
                            link_label: feature.link_label.to_string(),
                            slug: feature.slug.to_string(),
                        }
                    }
                }
                div { class: "mt-10 grid gap-4 sm:grid-cols-2 lg:grid-cols-3",
                    for (title, body, slug) in DX_CAPABILITIES {
                        DxCapabilityCard {
                            title: (*title).to_string(),
                            body: (*body).to_string(),
                            slug: (*slug).to_string(),
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn IdeFeatureCard(
    index: String,
    title: String,
    summary: String,
    screenshot: String,
    screenshot_alt: String,
    link_label: String,
    slug: String,
) -> Element {
    rsx! {
        article { class: "flex flex-col overflow-hidden rounded-xl border border-border bg-surface/70",
            div { class: "flex items-center justify-between border-b border-border px-4 py-2.5 font-mono text-xs text-text-faint",
                span { class: "text-text", "{index}" }
                span { "{link_label}" }
            }
            img {
                src: "{screenshot}",
                alt: "{screenshot_alt}",
                loading: "lazy",
                class: "block aspect-[1600/984] w-full border-b border-border bg-bg object-cover",
            }
            div { class: "flex flex-1 flex-col p-5",
                h3 { class: "text-base font-semibold text-text", "{title}" }
                p { class: "mt-2 flex-1 text-xs leading-relaxed text-text-muted sm:text-sm", "{summary}" }
                Link {
                    class: "action-spring group mt-4 inline-flex w-fit items-center gap-1.5 text-xs font-medium text-link no-underline hover:text-link-hover sm:text-sm",
                    to: Route::DocPage { slug },
                    "Read {link_label}"
                    span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
                }
            }
        }
    }
}

#[component]
fn DxCapabilityCard(title: String, body: String, slug: String) -> Element {
    rsx! {
        Link {
            class: "action-spring group flex flex-col justify-between rounded-xl border border-border bg-surface/40 p-5 no-underline hover:border-border-strong hover:bg-surface/80 active:scale-[0.99]",
            to: Route::DocPage { slug },
            div {
                h3 { class: "text-sm font-semibold text-text transition-colors group-hover:text-link", "{title}" }
                p { class: "mt-2 text-xs leading-relaxed text-text-muted", "{body}" }
            }
            span { class: "mt-4 inline-flex items-center gap-1 font-mono text-[11px] text-text-faint transition-colors group-hover:text-link",
                "Learn more"
                span { class: "inline-block transition-transform duration-200 group-hover:translate-x-1", "→" }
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
                    div { class: "mb-3 flex items-center gap-2 font-mono text-xs text-text-faint",
                        span { "01 / CLI" }
                        span { class: "hidden sm:inline", "· desktop · web · tui · mobile · service" }
                    }
                    div { class: "group relative",
                        CopyButton {
                            text: CLI_EXAMPLE.to_string(),
                            toast_message: "CLI commands copied".to_string(),
                            overlay: true,
                        }
                        pre { class: "action-spring overflow-x-auto rounded-xl border border-border bg-code-bg p-4 hover:border-border-strong",
                            code {
                                class: "font-mono text-xs leading-relaxed sm:text-sm",
                                dangerous_inner_html: "{cli_html}",
                            }
                        }
                    }
                    p { class: "mt-4 text-sm text-text-muted",
                        "One CLI onboards contributors with interactive setup, scaffolds projects, auto-compiles Tailwind CSS, reloads during development, runs any example, and bundles platform artifacts."
                    }
                }
                div { class: "p-6 sm:p-8",
                    div { class: "mb-3 flex items-center gap-2 font-mono text-xs text-text-faint",
                        span { "02 / src/main.rs" }
                        span { class: "hidden sm:inline", "· vmux_sdk (MIT OR Apache-2.0)" }
                    }
                    div { class: "group relative",
                        CopyButton {
                            text: RUST_EXAMPLE.to_string(),
                            toast_message: "Rust example copied".to_string(),
                            overlay: true,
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
                    "Read the DX and framework guides"
                }
                ol { class: "mt-8 divide-y divide-border border-y border-border",
                    GuideLink { number: "01", title: "Getting started (DX)", description: "Interactive vmux setup, worktrees, local builds, and your first change.", slug: "getting-started" }
                    GuideLink { number: "02", title: "Framework overview", description: "CLI workflow, external SDK validation, and version pinning.", slug: "framework" }
                    GuideLink { number: "03", title: "Framework quickstart", description: "Scaffold with vmux new, serve locally, and write a typed desktop or headless app.", slug: "framework-quickstart" }
                    GuideLink { number: "04", title: "Examples catalog", description: "42 runnable Desktop, Web, TUI, Mobile, Service, feature, and primitive examples.", slug: "framework-examples" }
                    GuideLink { number: "05", title: "Core concepts", description: "The eight primitives, entity vocabulary, operation policies, async tasks, and autosave.", slug: "framework-core-concepts" }
                    GuideLink { number: "06", title: "Windows, pages, and menus", description: "WindowHostPlugin, PageHostPlugin, UiState/UiEvent IPC, native menus, and web hosting.", slug: "framework-windows-and-pages" }
                    GuideLink { number: "07", title: "Testing and plugin authoring", description: "Deterministic headless tests, feature.ron manifests, and isolated product namespaces.", slug: "framework-testing-and-plugins" }
                    GuideLink { number: "08", title: "Crates and macros reference", description: "Feature matrix, attribute macros, target support, and crates.io publish order.", slug: "framework-reference" }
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
