use dioxus::prelude::*;

use crate::Route;
use crate::hooks::use_section_spy;
use crate::i18n::{localize_href, t};
use crate::lightbox::ExpandableImage;
use crate::sidebar::{DocSidebar, SidebarGroup, SidebarItem, SidebarSubgroup};
use crate::site::{
    CopyButton, DownloadButton, INSTALL_CMD, SectionAnchorButton, SiteFooter, SiteNav,
};

#[derive(PartialEq)]
struct ProductSpec {
    slug: &'static str,
    icon_slug: &'static str,
    badge_key: &'static str,
    title_key: &'static str,
    lead_key: &'static str,
    detail_key: &'static str,
    command: Option<&'static str>,
    screenshot: &'static str,
    alt_key: &'static str,
    links: &'static [(&'static str, &'static str)],
    primary_download: bool,
}

const PRODUCTS: &[ProductSpec] = &[
    ProductSpec {
        slug: "desktop",
        icon_slug: "layout",
        badge_key: "prod-desktop-badge",
        title_key: "prod-desktop-title",
        lead_key: "prod-desktop-lead",
        detail_key: "prod-desktop-detail",
        command: None,
        screenshot: "/screenshots/workspace-overview.png",
        alt_key: "prod-desktop-alt",
        links: &[
            ("/features#browser", "Chromium Browser"),
            ("/features#code-editor", "Code Editor"),
            ("/features#agents", "Any ACP Agent"),
        ],
        primary_download: true,
    },
    ProductSpec {
        slug: "tui",
        icon_slug: "terminal",
        badge_key: "prod-tui-badge",
        title_key: "prod-tui-title",
        lead_key: "prod-tui-lead",
        detail_key: "prod-tui-detail",
        command: Some("vmux tui"),
        screenshot: "/screenshots/feature-terminal.png",
        alt_key: "prod-tui-alt",
        links: &[
            ("/features#terminal", "Persistent Terminal"),
            ("/features#git", "Git Review"),
            ("/features#approvals", "Explicit Tool Approvals"),
        ],
        primary_download: false,
    },
    ProductSpec {
        slug: "mobile",
        icon_slug: "remote",
        badge_key: "prod-mobile-badge",
        title_key: "prod-mobile-title",
        lead_key: "prod-mobile-lead",
        detail_key: "prod-mobile-detail",
        command: None,
        screenshot: "/screenshots/remote-iphone.png",
        alt_key: "prod-mobile-alt",
        links: &[
            ("/features#remote", "iOS Companion"),
            ("/features#approvals", "Explicit Tool Approvals"),
            ("/features#simulator", "iOS Simulator"),
        ],
        primary_download: false,
    },
    ProductSpec {
        slug: "cli-service",
        icon_slug: "containers",
        badge_key: "prod-cli-badge",
        title_key: "prod-cli-title",
        lead_key: "prod-cli-lead",
        detail_key: "prod-cli-detail",
        command: Some(INSTALL_CMD),
        screenshot: "/screenshots/feature-inspector.png",
        alt_key: "prod-cli-alt",
        links: &[
            ("/sdk#host", "Portable Host"),
            ("/sdk#quickstart", "Quickstart"),
            ("/features#linux-vm", "Built-in Linux VM"),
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
            items: PRODUCTS
                .iter()
                .map(|p| SidebarItem {
                    slug: p.slug.to_string(),
                    icon_slug: Some(p.icon_slug.to_string()),
                    label: t(p.title_key).to_string(),
                    nested: false,
                })
                .collect(),
        }],
    }
}

#[component]
pub fn ProductFeatureSections() -> Element {
    rsx! {
        for product in PRODUCTS {
            ProductSection { product }
        }
    }
}

#[component]
pub fn Products() -> Element {
    let mut active_slug = use_signal(|| PRODUCTS[0].slug.to_string());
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

                    div { class: "divide-y divide-border",
                        for product in PRODUCTS {
                            ProductSection { product }
                        }
                    }
                }

                ProductsClosingCta {}
            }
            SiteFooter {}
        }
    }
}

#[component]
fn ProductSection(product: &'static ProductSpec) -> Element {
    let stage_tone = match product.slug {
        "desktop" => "media-stage media-stage-workspace",
        "tui" => "media-stage media-stage-tools",
        "mobile" => "media-stage media-stage-agents",
        _ => "media-stage media-stage-framework",
    };

    rsx! {
        section {
            id: "{product.slug}",
            "data-product": "{product.slug}",
            "data-feature": "{product.slug}",
            class: "scroll-mt-24 py-12 sm:py-16",
            div { class: "flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint",
                        "{t(product.badge_key)}"
                    }
                    h2 { class: "group/heading mt-1.5 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                        span { "{t(product.title_key)}" }
                        SectionAnchorButton { id: product.slug.to_string() }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        "{t(product.lead_key)}"
                    }
                }
                if product.primary_download {
                    DownloadButton {}
                }
            }

            if let Some(cmd) = product.command {
                div { class: "group mt-5 flex items-center justify-between gap-3 rounded-xl border border-border-strong bg-code-bg px-4 py-2.5",
                    code { class: "min-w-0 truncate font-mono text-xs text-text sm:text-sm",
                        "$ {cmd}"
                    }
                    CopyButton {
                        text: cmd.to_string(),
                        toast_message: t("toast-command-copied").to_string(),
                    }
                }
            }

            div { class: "mt-6",
                div { class: "{stage_tone}",
                    div { class: "media-window",
                        ExpandableImage {
                            src: product.screenshot.to_string(),
                            alt: t(product.alt_key).to_string(),
                            class: "media-blur-reveal block h-full w-full object-cover".to_string(),
                        }
                    }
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
    }
}

#[component]
fn ProductsClosingCta() -> Element {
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
                        to: Route::features(crate::i18n::current_locale()),
                        "{t(\"nav-features\")} →"
                    }
                }
            }
        }
    }
}
