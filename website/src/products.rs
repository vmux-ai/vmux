use dioxus::prelude::*;

use crate::Route;
use crate::demos;
use crate::framework::ClientSwitcherBar;
use crate::hooks::use_section_spy;
use crate::i18n::{localize_href, t};
use crate::lightbox::ExpandableImage;
use crate::sidebar::{DocSidebar, SidebarGroup, SidebarItem, SidebarSubgroup};
use crate::site::{
    CopyButton, DownloadButton, INSTALL_CMD, SectionAnchorButton, SiteFooter, SiteNav,
    TryInVmuxButton,
};
use crate::video_player::ChapterVideoPlayer;

#[derive(PartialEq)]
enum ProductVisual {
    Video {
        demo_slug: &'static str,
        fallback_src: &'static str,
        alt_key: &'static str,
        stage_tone: &'static str,
    },
    Image {
        src: &'static str,
        alt_key: &'static str,
        stage_tone: &'static str,
    },
    Terminal {
        label: &'static str,
        lines: &'static [&'static str],
    },
}

#[derive(PartialEq)]
struct ProductSpec {
    tab_label: &'static str,
    badge_key: &'static str,
    lead_key: &'static str,
    detail_key: &'static str,
    command: Option<&'static str>,
    visual: ProductVisual,
    links: &'static [(&'static str, &'static str)],
    primary_download: bool,
}

const CLI_PREVIEW_LINES: &[&str] = &[
    "$ vmux --help",
    "Vmux command-line interface",
    "",
    "Commands:",
    "  desktop    Run the desktop app, building first if missing",
    "  tui        Open the interactive playful Vmux developer TUI",
    "  start      Start or resume an ACP coding agent session",
    "  service    Manage the vmux background service",
    "  container  Manage the Vmux Linux VM and Docker engine",
    "  terminal   Run commands and interact with Vmux terminals",
    "  remote     Manage remote access",
    "  workflow   List and run local YAML workflows",
];

const PRODUCTS: &[ProductSpec] = &[
    ProductSpec {
        tab_label: "Desktop",
        badge_key: "prod-desktop-badge",
        lead_key: "prod-desktop-lead",
        detail_key: "prod-desktop-detail",
        command: None,
        visual: ProductVisual::Video {
            demo_slug: "hero",
            fallback_src: "/screenshots/layout-panes.png",
            alt_key: "prod-desktop-alt",
            stage_tone: "media-stage media-stage-workspace",
        },
        links: &[
            ("/features#browser", "Chromium Browser"),
            ("/features#code-editor", "Code Editor"),
            ("/features#agents", "Any ACP Agent"),
        ],
        primary_download: true,
    },
    ProductSpec {
        tab_label: "TUI",
        badge_key: "prod-tui-badge",
        lead_key: "prod-tui-lead",
        detail_key: "prod-tui-detail",
        command: Some("vmux tui"),
        visual: ProductVisual::Video {
            demo_slug: "product-tui",
            fallback_src: "/screenshots/product-tui.png",
            alt_key: "prod-tui-alt",
            stage_tone: "media-stage media-stage-tools",
        },
        links: &[
            ("/features#terminal", "Persistent Terminal"),
            ("/features#git", "Git Review"),
            ("/features#approvals", "Explicit Tool Approvals"),
        ],
        primary_download: false,
    },
    ProductSpec {
        tab_label: "Mobile",
        badge_key: "prod-mobile-badge",
        lead_key: "prod-mobile-lead",
        detail_key: "prod-mobile-detail",
        command: None,
        visual: ProductVisual::Image {
            src: "/screenshots/remote-iphone.png",
            alt_key: "prod-mobile-alt",
            stage_tone: "media-stage media-stage-agents",
        },
        links: &[
            ("/features#remote", "iOS Companion"),
            ("/features#approvals", "Explicit Tool Approvals"),
        ],
        primary_download: false,
    },
    ProductSpec {
        tab_label: "CLI",
        badge_key: "prod-cli-badge",
        lead_key: "prod-cli-lead",
        detail_key: "prod-cli-detail",
        command: Some(INSTALL_CMD),
        visual: ProductVisual::Terminal {
            label: "Terminal · vmux --help",
            lines: CLI_PREVIEW_LINES,
        },
        links: &[
            ("/sdk#host", "Portable Host"),
            ("/sdk#quickstart", "Quickstart"),
        ],
        primary_download: false,
    },
];

pub fn products_sidebar_group() -> SidebarGroup {
    SidebarGroup {
        label: Some(t("nav-products").to_string()),
        subgroups: vec![SidebarSubgroup {
            label: None,
            icon_slug: None,
            rail: true,
            items: vec![
                SidebarItem {
                    slug: "clients".to_string(),
                    icon_slug: Some("layout".to_string()),
                    label: t("nav-products").to_string(),
                    nested: false,
                },
                SidebarItem {
                    slug: "quickstart".to_string(),
                    icon_slug: Some("framework-quickstart".to_string()),
                    label: t("fw-nav-quickstart").to_string(),
                    nested: false,
                },
            ],
        }],
    }
}

#[component]
fn QuickstartSection() -> Element {
    let mut step = use_signal(|| 0usize);
    let current = step().min(2);
    let step_heads = [
        t("feat-qs-s1-head"),
        t("feat-qs-s2-head"),
        t("feat-qs-s3-head"),
    ];
    let step_details = [
        t("feat-qs-s1-detail"),
        t("feat-qs-s2-detail"),
        t("feat-qs-s3-detail"),
    ];

    rsx! {
        section {
            id: "quickstart",
            "data-product": "quickstart",
            "data-feature": "quickstart",
            class: "group/try scroll-mt-24 py-12 sm:py-16",
            div { class: "flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    h2 { class: "group/heading flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        span { "{t(\"fw-nav-quickstart\")}" }
                        SectionAnchorButton { id: "quickstart".to_string() }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        "{t(\"feat-qs-lead\")}"
                    }
                }
                if current == 0 {
                    DownloadButton {}
                } else if current == 1 {
                    TryInVmuxButton { url: "vmux://start/onboarding/agent".to_string() }
                } else {
                    TryInVmuxButton { url: "vmux://start/".to_string() }
                }
            }

            div { class: "mt-6 grid gap-6 lg:grid-cols-[minmax(0,1fr)_18.5rem] lg:items-start",
                div { class: "min-w-0",
                    if current == 0 {
                        div { class: "code-surface group overflow-hidden rounded-xl border",
                            div { class: "flex items-center justify-between gap-3 border-b border-white/10 bg-white/[0.04] px-4 py-2.5",
                                div { class: "flex min-w-0 flex-1 items-center gap-2 font-mono text-xs sm:text-sm",
                                    span { class: "select-none text-white/40", "$" }
                                    code { class: "min-w-0 truncate text-[#f0f3f7]", "{INSTALL_CMD}" }
                                }
                                CopyButton {
                                    text: INSTALL_CMD.to_string(),
                                    toast_message: t("toast-install-copied").to_string(),
                                    dark_surface: true,
                                }
                            }
                            pre { class: "m-0 overflow-x-auto px-4 py-4",
                                code { class: "block font-mono text-xs leading-6 text-[#cbd5e1] sm:text-[13px]",
                                    span { class: "block",
                                        span { class: "select-none text-white/40", "$ " }
                                        span { class: "text-[#f0f3f7]", "vmux desktop" }
                                        span { class: "text-[#9ca3af]", "    # launch Vmux Desktop (macOS Apple Silicon)" }
                                    }
                                    span { class: "block",
                                        span { class: "select-none text-white/40", "$ " }
                                        span { class: "text-[#f0f3f7]", "vmux tui" }
                                        span { class: "text-[#9ca3af]", "        # launch keyboard-first terminal workspace" }
                                    }
                                    span { class: "block",
                                        span { class: "select-none text-white/40", "$ " }
                                        span { class: "text-[#f0f3f7]", "vmux start" }
                                        span { class: "text-[#9ca3af]", "      # start or resume an ACP agent session" }
                                    }
                                }
                            }
                        }
                    } else if current == 1 {
                        div { class: "media-stage media-stage-agents",
                            div { class: "media-window",
                                ExpandableImage {
                                    key: "qs-onboarding",
                                    src: "/screenshots/feature-onboarding.png".to_string(),
                                    alt: "Conversational Agent Onboarding authenticating Claude Code, Codex, Gemini CLI, or Mistral Vibe".to_string(),
                                    class: "media-blur-reveal block h-full w-full object-cover".to_string(),
                                }
                            }
                        }
                    } else {
                        div { class: "media-stage media-stage-workspace",
                            div { class: "media-window",
                                ExpandableImage {
                                    key: "qs-start",
                                    src: "/screenshots/feature-start-page.png".to_string(),
                                    alt: "Prompt-first Vmux Start page for opening URLs, attaching @ files, and starting ACP Sessions".to_string(),
                                    class: "media-blur-reveal block h-full w-full object-cover".to_string(),
                                }
                            }
                        }
                    }
                }
                ol {
                    role: "tablist",
                    aria_label: "Quickstart steps",
                    class: "m-0 flex list-none flex-col border-l border-border",
                    for (idx, label) in step_heads.iter().enumerate() {
                        li { key: "qs-{idx}",
                            button {
                                r#type: "button",
                                role: "tab",
                                aria_selected: if idx == current { "true" } else { "false" },
                                class: if idx == current {
                                    "-ml-px relative flex w-full cursor-pointer items-baseline gap-3 border-l-2 border-text py-2.5 pl-4 pr-2 text-left transition-colors duration-150 focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40"
                                } else {
                                    "-ml-px relative flex w-full cursor-pointer items-baseline gap-3 border-l-2 border-transparent py-2.5 pl-4 pr-2 text-left transition-colors duration-150 hover:border-border-strong focus:outline-none focus-visible:ring-1 focus-visible:ring-text/40"
                                },
                                onclick: move |_| step.set(idx),
                                span {
                                    class: if idx == current {
                                        "shrink-0 font-mono text-[11px] text-text"
                                    } else {
                                        "shrink-0 font-mono text-[11px] text-text-faint"
                                    },
                                    "0{idx + 1}"
                                }
                                div { class: "min-w-0 flex-1",
                                    p {
                                        class: if idx == current {
                                            "text-sm font-medium text-text"
                                        } else {
                                            "text-sm font-medium text-text-muted"
                                        },
                                        "{label}"
                                    }
                                    div {
                                        class: if idx == current {
                                            "grid grid-rows-[1fr] opacity-100 transition-[grid-template-rows,opacity] duration-300 ease-out"
                                        } else {
                                            "grid grid-rows-[0fr] opacity-0 transition-[grid-template-rows,opacity] duration-300 ease-out"
                                        },
                                        div { class: "overflow-hidden",
                                            p { class: "pt-1 text-xs leading-relaxed text-text-muted",
                                                "{step_details[idx]}"
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn ProductFeatureSections() -> Element {
    let mut active_idx = use_signal(|| 0usize);
    let current = active_idx().min(PRODUCTS.len().saturating_sub(1));
    let product = &PRODUCTS[current];
    let clients: Vec<&'static str> = PRODUCTS.iter().map(|p| p.tab_label).collect();

    rsx! {
        section {
            id: "clients",
            "data-product": "clients",
            "data-feature": "clients",
            class: "scroll-mt-24 py-12 sm:py-16",
            div { class: "flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
                        "{t(product.badge_key)}"
                    }
                    h2 { class: "group/heading mt-1.5 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        span { "{t(\"prod-title\")}" }
                        SectionAnchorButton { id: "clients".to_string() }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        "{t(product.lead_key)}"
                    }
                }
                if product.primary_download {
                    DownloadButton {}
                }
            }

            div { class: "mt-5",
                ClientSwitcherBar {
                    clients,
                    active: current,
                    onselect: move |idx| active_idx.set(idx),
                }
            }

            if let Some(cmd) = product.command {
                div { class: "group mt-4 flex items-center justify-between gap-3 rounded-xl border border-border-strong bg-code-bg px-4 py-2.5",
                    code { class: "min-w-0 truncate font-mono text-xs text-text sm:text-sm",
                        "$ {cmd}"
                    }
                    CopyButton {
                        text: cmd.to_string(),
                        toast_message: t("toast-command-copied").to_string(),
                    }
                }
            }

            div { class: "mt-5",
                match product.visual {
                    ProductVisual::Video { demo_slug, fallback_src, alt_key, stage_tone } => {
                        if let Some(entry) = demos::catalog().find_recorded(demo_slug) {
                            rsx! {
                                ChapterVideoPlayer {
                                    key: "{entry.slug}",
                                    entry,
                                    media_base_url: demos::catalog().effective_media_base_url().to_string(),
                                    always_mounted: false,
                                    side_chapters: entry.chapters.len() > 1,
                                }
                            }
                        } else {
                            rsx! {
                                div { class: "{stage_tone}",
                                    div { class: "media-window",
                                        ExpandableImage {
                                            key: "{fallback_src}",
                                            src: fallback_src.to_string(),
                                            alt: t(alt_key).to_string(),
                                            class: "media-blur-reveal block h-full w-full object-cover".to_string(),
                                        }
                                    }
                                }
                            }
                        }
                    }
                    ProductVisual::Image { src, alt_key, stage_tone } => rsx! {
                        div { class: "{stage_tone}",
                            div { class: "media-window",
                                ExpandableImage {
                                    key: "{src}",
                                    src: src.to_string(),
                                    alt: t(alt_key).to_string(),
                                    class: "media-blur-reveal block h-full w-full object-cover".to_string(),
                                }
                            }
                        }
                    },
                    ProductVisual::Terminal { label, lines } => rsx! {
                        div { class: "code-surface group overflow-hidden rounded-xl border",
                            div { class: "border-b border-white/10 bg-white/[0.04] px-4 py-2 font-mono text-xs text-[#9ca3af]",
                                "{label}"
                            }
                            pre { class: "m-0 overflow-x-auto px-4 py-4",
                                code { class: "block font-mono text-xs leading-6 sm:text-[13px]",
                                    for line in lines {
                                        if let Some(cmd) = line.strip_prefix("$ ") {
                                            span { class: "block",
                                                span { class: "select-none text-white/40", "$ " }
                                                span { class: "text-[#f0f3f7]", "{cmd}" }
                                            }
                                        } else if line.is_empty() {
                                            span { class: "block h-2.5" }
                                        } else {
                                            span { class: "block text-[#cbd5e1]", "{line}" }
                                        }
                                    }
                                }
                            }
                        }
                    },
                }
            }

            p { class: "mt-4 max-w-2xl text-sm leading-relaxed text-text-muted",
                "{t(product.detail_key)}"
            }

            div { class: "mt-3 flex flex-wrap gap-x-4 gap-y-1.5 text-xs",
                for (href, fallback) in product.links {
                    a {
                        class: "action-spring group inline-flex items-center gap-1.5 text-text-muted no-underline transition-colors hover:text-text active:scale-[0.98]",
                        href: "{localize_href(href)}",
                        {crate::site::related_link_label(href, fallback)}
                        span { class: "inline-block text-text-faint transition-transform duration-200 group-hover:translate-x-0.5 group-hover:text-text-muted", "→" }
                    }
                }
            }
        }
        QuickstartSection {}
    }
}

#[component]
pub fn Products() -> Element {
    let mut active_slug = use_signal(|| "clients".to_string());
    use_section_spy("[data-product]", active_slug);
    let current_slug = active_slug();
    let sidebar_groups = vec![products_sidebar_group()];

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                section { class: "border-b border-border",
                    div { class: "mx-auto max-w-6xl px-6 pb-12 pt-14 sm:pb-14 sm:pt-18",
                        p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                            "{t(\"prod-kicker\")}"
                        }
                        h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                            "{t(\"prod-title\")}"
                        }
                        p { class: "mt-4 max-w-2xl text-base leading-relaxed text-text-muted",
                            "{t(\"prod-subtitle\")}"
                        }
                    }
                }

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    DocSidebar {
                        aria_label: "Vmux products".to_string(),
                        groups: sidebar_groups,
                        active_slug: current_slug,
                        on_select: move |slug| active_slug.set(slug),
                    }

                    div { class: "min-w-0 divide-y divide-border",
                        ProductFeatureSections {}
                    }
                }

                ProductsClosingCta {}
            }
            SiteFooter {}
        }
    }
}

#[component]
fn ProductsClosingCta() -> Element {
    let locale = crate::i18n::current_locale();
    rsx! {
        section { class: "border-t border-border",
            div { class: "mx-auto flex max-w-6xl flex-wrap items-center justify-between gap-6 px-6 py-14",
                div {
                    p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                        "{t(\"prod-cta-kicker\")}"
                    }
                    h2 { class: "mt-2 text-2xl font-semibold tracking-tight text-text sm:text-3xl",
                        "{t(\"prod-cta-title\")}"
                    }
                }
                div { class: "flex flex-wrap items-center gap-3",
                    DownloadButton {}
                    Link {
                        class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                        to: Route::features(locale),
                        "{t(\"nav-features\")} →"
                    }
                    Link {
                        class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                        to: Route::framework(locale),
                        "{t(\"nav-framework\")} →"
                    }
                }
            }
        }
    }
}
