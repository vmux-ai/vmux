use std::sync::LazyLock;

use dioxus::prelude::*;

use crate::hooks::use_section_spy;
use crate::i18n::{t, t_or};
use crate::lightbox::ExpandableImage;
use crate::markdown;
use crate::mdx::MdxDocument;
use crate::mdx::render::{InlineText, MdxBlocks};
use crate::sidebar::{DocSidebar, SidebarGroup, SidebarItem, SidebarSubgroup};
use crate::site::{
    CopyButton, SectionAnchorButton, SiteFooter, SiteNav, TryInVmuxButton, run_prompt_deep_link,
};

pub use self::sections::{
    ArchitectureDiagram, ClientSwitcherBar, ClientVariantStage, DebugCards, ExamplesGrid,
    ExtendWorkflowSteps, FooterLinks, HostDiagram, IpcFlowDiagram, LicenseCards,
};
pub use self::tracks::{HostUiTrackSwitcher, QuickstartTrackSwitcher};

mod sections;
mod tracks;

#[derive(PartialEq)]
struct FrameworkDoc {
    slug: String,
    parent: Option<String>,
    icon_slug: String,
    nav_title: String,
    body_key: String,
    try_url: Option<String>,
    try_prompt: Option<String>,
    doc: MdxDocument,
}

const FRAMEWORK_MDX_SOURCES: &[(&str, &str)] = &[
    (
        "01-about.mdx",
        include_str!("../content/framework/01-about.mdx"),
    ),
    (
        "02-quickstart.mdx",
        include_str!("../content/framework/02-quickstart.mdx"),
    ),
    (
        "03-architecture.mdx",
        include_str!("../content/framework/03-architecture.mdx"),
    ),
    (
        "04-ecs-architecture.mdx",
        include_str!("../content/framework/04-ecs-architecture.mdx"),
    ),
    (
        "05-state-and-events.mdx",
        include_str!("../content/framework/05-state-and-events.mdx"),
    ),
    (
        "05-plugins.mdx",
        include_str!("../content/framework/05-plugins.mdx"),
    ),
    (
        "04-host.mdx",
        include_str!("../content/framework/04-host.mdx"),
    ),
    (
        "07b-design-system.mdx",
        include_str!("../content/framework/07b-design-system.mdx"),
    ),
    (
        "07-examples.mdx",
        include_str!("../content/framework/07-examples.mdx"),
    ),
    (
        "06-extend-vmux.mdx",
        include_str!("../content/framework/06-extend-vmux.mdx"),
    ),
    (
        "08-testing.mdx",
        include_str!("../content/framework/08-testing.mdx"),
    ),
    (
        "09-licensing.mdx",
        include_str!("../content/framework/09-licensing.mdx"),
    ),
];

fn parse_framework_mdx(file: &str, raw: &str) -> Result<FrameworkDoc, String> {
    let doc = MdxDocument::parse(raw).map_err(|e| format!("{file}: {e}"))?;
    Ok(FrameworkDoc {
        slug: doc.required("slug").map_err(|e| format!("{file}: {e}"))?,
        parent: doc.field("parent").map(str::to_string),
        icon_slug: doc.required("icon").map_err(|e| format!("{file}: {e}"))?,
        nav_title: doc
            .required("nav_title")
            .map_err(|e| format!("{file}: {e}"))?,
        body_key: doc
            .required("body_key")
            .map_err(|e| format!("{file}: {e}"))?,
        try_url: doc.field("try_url").map(str::to_string),
        try_prompt: doc.field("try_prompt").map(str::to_string),
        doc,
    })
}

static FRAMEWORK_DOCS: LazyLock<Vec<FrameworkDoc>> = LazyLock::new(|| {
    FRAMEWORK_MDX_SOURCES
        .iter()
        .map(|(file, raw)| parse_framework_mdx(file, raw).expect("valid framework MDX"))
        .collect()
});

#[component]
pub fn Framework() -> Element {
    let docs = &*FRAMEWORK_DOCS;
    let mut active_slug = use_signal(|| docs[0].slug.clone());
    use_section_spy("[data-framework]", active_slug);
    let current_slug = active_slug();

    let sidebar_groups = vec![SidebarGroup {
        label: None,
        subgroups: vec![SidebarSubgroup {
            label: None,
            icon_slug: None,
            rail: false,
            items: docs
                .iter()
                .map(|item| SidebarItem {
                    slug: item.slug.clone(),
                    icon_slug: item.parent.is_none().then(|| item.icon_slug.clone()),
                    label: t_or(&format!("fw-nav-{}", item.slug), &item.nav_title),
                    nested: item.parent.is_some(),
                })
                .collect(),
        }],
    }];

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
                                "{t(\"fw-nav-quickstart\")} →"
                            }
                            a {
                                class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                href: "#about",
                                "{t(\"fw-nav-about\")}"
                            }
                            a {
                                class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                href: "#examples",
                                "{t(\"fw-nav-examples\")}"
                            }
                        }
                    }
                }

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    DocSidebar {
                        aria_label: "Framework sections".to_string(),
                        groups: sidebar_groups,
                        active_slug: current_slug,
                        on_select: move |slug| active_slug.set(slug),
                    }

                    div { class: "min-w-0 divide-y divide-border",
                        for section in docs.iter() {
                            FrameworkMdxSection { section }
                        }
                    }
                }
            }
            SiteFooter {}
        }
    }
}

#[component]
fn FrameworkMdxSection(section: &'static FrameworkDoc) -> Element {
    let try_url = section
        .try_url
        .clone()
        .or_else(|| section.try_prompt.as_deref().map(run_prompt_deep_link));
    let is_subsection = section.parent.is_some();
    let heading = t_or(&format!("fw-nav-{}", section.slug), &section.nav_title);
    rsx! {
        section {
            id: "{section.slug}",
            "data-framework": "{section.slug}",
            class: if is_subsection {
                "scroll-mt-24 py-10 sm:py-12"
            } else {
                "scroll-mt-24 py-12 sm:py-16"
            },
            div { class: "group/try flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    if is_subsection {
                        h3 { class: "group/heading flex items-center gap-1.5 text-xl font-semibold tracking-[-0.02em] text-text sm:text-2xl",
                            span { InlineText { text: heading } }
                            SectionAnchorButton { id: section.slug.clone() }
                        }
                    } else {
                        h2 { class: "group/heading flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text sm:text-3xl",
                            span { InlineText { text: heading } }
                            SectionAnchorButton { id: section.slug.clone() }
                        }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted sm:text-base",
                        InlineText { text: t(&section.body_key).to_string() }
                    }
                }
                if let Some(url) = try_url {
                    TryInVmuxButton { url }
                }
            }
            MdxBlocks { blocks: section.doc.blocks.clone() }
        }
    }
}

#[component]
pub fn TutorialFigure(src: String, alt: String, caption: String) -> Element {
    rsx! {
        figure { class: "mt-5",
            div { class: "media-stage media-stage-framework",
                div { class: "media-window",
                    ExpandableImage {
                        src,
                        alt,
                    }
                }
            }
            figcaption { class: "mt-2.5 text-xs text-text-muted",
                InlineText { text: caption }
            }
        }
    }
}

#[component]
pub(crate) fn TargetIcon(target: &'static str) -> Element {
    rsx! {
        span {
            title: "{target}",
            aria_label: "{target}",
            class: "inline-flex h-5 w-5 shrink-0 items-center justify-center rounded-md",
            match target {
                "Dioxus Rust UI" | "Rust Dioxus (rkyv)" | "Full Rust (Dioxus)" => rsx! {
                    svg {
                        class: "h-4 w-4",
                        view_box: "0 0 24 24",
                        fill: "none",
                        "aria-hidden": "true",
                        path {
                            d: "M17.5 2C17.5 9 6.5 15 6.5 22",
                            stroke: "#E96020",
                            stroke_width: "3",
                            stroke_linecap: "butt",
                        }
                        line {
                            x1: "7.8",
                            y1: "5.4",
                            x2: "16.8",
                            y2: "5.4",
                            stroke: "#475569",
                            stroke_width: "1.9",
                            stroke_linecap: "round",
                        }
                        line {
                            x1: "9.3",
                            y1: "8.5",
                            x2: "15.2",
                            y2: "8.5",
                            stroke: "#475569",
                            stroke_width: "1.9",
                            stroke_linecap: "round",
                        }
                        line {
                            x1: "8.8",
                            y1: "15.5",
                            x2: "14.7",
                            y2: "15.5",
                            stroke: "#475569",
                            stroke_width: "1.9",
                            stroke_linecap: "round",
                        }
                        line {
                            x1: "7.2",
                            y1: "18.6",
                            x2: "16.2",
                            y2: "18.6",
                            stroke: "#475569",
                            stroke_width: "1.9",
                            stroke_linecap: "round",
                        }
                        path {
                            d: "M6.5 2C6.5 9 17.5 15 17.5 22",
                            stroke: "#00A8D6",
                            stroke_width: "3",
                            stroke_linecap: "butt",
                        }
                    }
                },
                "React (@vmux/sdk/react)" | "React / JS UI (@vmux/sdk)" => rsx! {
                    svg {
                        class: "h-4 w-4",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "#149ECA",
                        stroke_width: "1.7",
                        "aria-hidden": "true",
                        circle { cx: "12", cy: "12", r: "2", fill: "#149ECA", stroke: "none" }
                        ellipse { cx: "12", cy: "12", rx: "10", ry: "4.2" }
                        ellipse { cx: "12", cy: "12", rx: "10", ry: "4.2", transform: "rotate(60 12 12)" }
                        ellipse { cx: "12", cy: "12", rx: "10", ry: "4.2", transform: "rotate(120 12 12)" }
                    }
                },
                "Vanilla JS (@vmux/sdk)" | "JS/TS" => rsx! {
                    svg {
                        class: "h-4 w-4",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        rect {
                            x: "2.5",
                            y: "2.5",
                            width: "19",
                            height: "19",
                            rx: "3.5",
                            fill: "#F7DF1E",
                            stroke: "#D4B800",
                            stroke_width: "1",
                        }
                        path {
                            d: "M10.8 9.2v5.2a1.6 1.6 0 0 1-1.6 1.6h-.6",
                            stroke: "#1E293B",
                            stroke_width: "1.9",
                        }
                        path {
                            d: "M17 10.3c-.4-.7-1.1-1-1.9-1-1 0-1.7.6-1.7 1.4 0 1 1 1.3 2 1.7 1 .4 1.8.8 1.8 1.9 0 1-.8 1.7-2.1 1.7-1 0-1.8-.4-2.2-1.1",
                            stroke: "#1E293B",
                            stroke_width: "1.9",
                        }
                    }
                },
                "Desktop" => rsx! {
                    svg {
                        class: "h-3.5 w-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "#3B82F6",
                        stroke_width: "1.9",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        rect { x: "2", y: "3", width: "20", height: "14", rx: "2" }
                        path { d: "M8 21h8" }
                        path { d: "M12 17v4" }
                    }
                },
                "Web" => rsx! {
                    svg {
                        class: "h-3.5 w-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "#0EA5E9",
                        stroke_width: "1.9",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        circle { cx: "12", cy: "12", r: "10" }
                        path { d: "M2 12h20" }
                        path { d: "M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z" }
                    }
                },
                "TUI" | "CLI" => rsx! {
                    svg {
                        class: "h-3.5 w-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "#10B981",
                        stroke_width: "1.9",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        polyline { points: "4 17 10 11 4 5" }
                        line { x1: "12", y1: "19", x2: "20", y2: "19" }
                    }
                },
                "Mobile" => rsx! {
                    svg {
                        class: "h-3.5 w-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "#8B5CF6",
                        stroke_width: "1.9",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        rect { x: "5", y: "2", width: "14", height: "20", rx: "2" }
                        path { d: "M12 18h.01" }
                    }
                },
                _ => rsx! {
                    svg {
                        class: "h-3.5 w-3.5",
                        view_box: "0 0 24 24",
                        fill: "none",
                        stroke: "#F59E0B",
                        stroke_width: "1.9",
                        stroke_linecap: "round",
                        stroke_linejoin: "round",
                        "aria-hidden": "true",
                        rect { x: "2", y: "2", width: "20", height: "8", rx: "2" }
                        rect { x: "2", y: "14", width: "20", height: "8", rx: "2" }
                        line { x1: "6", y1: "6", x2: "6.01", y2: "6" }
                        line { x1: "6", y1: "18", x2: "6.01", y2: "18" }
                    }
                },
            }
        }
    }
}

#[component]
pub fn CodeBlock(
    label: String,
    lang: String,
    code: String,
    toast: String,
    #[props(default)] try_url: Option<String>,
) -> Element {
    let html = markdown::highlight_code(&lang, &code);
    rsx! {
        div { class: "code-surface group group/try relative overflow-hidden rounded-xl border transition-colors duration-200",
            div { class: "flex items-center justify-between border-b border-white/10 bg-white/[0.03] px-4 py-2 font-mono text-xs text-[#9ca3af]",
                span { "{label}" }
                div { class: "flex items-center gap-2",
                    CopyButton {
                        text: code,
                        toast_message: toast,
                        dark_surface: true,
                    }
                    if let Some(url) = try_url {
                        TryInVmuxButton { url }
                    }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_framework_mdx_sections_parse_and_render_blocks() {
        assert_eq!(FRAMEWORK_DOCS.len(), 12);
        for section in FRAMEWORK_DOCS.iter() {
            assert!(!section.slug.is_empty());
            let nav_key = format!("fw-nav-{}", section.slug);
            assert!(
                !crate::i18n::Locale::EnUs.lookup(&nav_key).is_empty(),
                "missing sidebar/section heading key {nav_key}"
            );
            assert!(
                !section.doc.blocks.is_empty(),
                "{} has empty MDX body",
                section.slug
            );
        }
    }
}
