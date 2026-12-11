use dioxus::prelude::*;

use crate::framework::CodeBlock;
use crate::hooks::use_section_spy;
use crate::i18n::{localize_href, t};
use crate::mdx::render::InlineText;
use crate::sidebar::{DocSidebar, SidebarGroup, SidebarItem, SidebarSubgroup};
use crate::site::{SectionAnchorButton, SiteFooter, SiteNav, TryInVmuxButton};

use self::data::DataViewersSections;
use self::navigation::NavigationFeedbackSections;
use self::primitives::PrimitivesFormsSections;

mod data;
mod navigation;
mod primitives;

const CODE_THEME_RUST: &str = r#"use dioxus::prelude::*;
use vmux_ui::hooks::use_theme;

#[component]
pub fn AppShell() -> Element {
    use_theme();
    rsx! {
        div { class: "min-h-screen bg-background text-foreground",
            div { class: "rounded-xl border border-border bg-card p-5",
                h1 { class: "text-base font-semibold", "Semantic tokens" }
                p { class: "text-sm text-muted-foreground", "Adapts to Light, Dark, and all 6 presets." }
            }
        }
    }
}"#;

const CODE_THEME_CSS: &str = r#":root[data-preset="ocean"] {
  --surface-hue: 235;
  --surface-chroma: 0.015;
  --primary: oklch(0.29 0.055 238);
}

:root[data-theme="dark"][data-preset="ocean"] {
  --surface-hue: 235;
  --surface-chroma: 0.018;
  --primary: oklch(0.88 0.04 235);
}"#;

#[component]
pub(super) fn ShowcaseSection(
    slug: &'static str,
    category: &'static str,
    title: &'static str,
    description: &'static str,
    code: &'static str,
    preview: Element,
) -> Element {
    let mut tab = use_signal(|| "preview");

    rsx! {
        section { id: "{slug}", "data-ui-section": "{slug}", class: "scroll-mt-24 py-12",
            div { class: "flex flex-wrap items-end justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "{category}" }
                    h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                        span { "{title}" }
                        SectionAnchorButton { id: slug.to_string() }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                        InlineText { text: description.to_string() }
                    }
                }
                div {
                    role: "tablist",
                    class: "inline-flex items-center gap-0.5 rounded-lg border border-border/80 bg-surface/70 p-0.5 text-xs",
                    button {
                        r#type: "button",
                        role: "tab",
                        aria_selected: if tab() == "preview" { "true" } else { "false" },
                        class: if tab() == "preview" {
                            "rounded-md bg-bg px-3 py-1 font-medium text-text shadow-xs ring-1 ring-border/60 transition-[background-color,color,box-shadow] duration-150 ease-out"
                        } else {
                            "rounded-md px-3 py-1 font-medium text-text-muted transition-colors duration-150 ease-out hover:text-text"
                        },
                        onclick: move |_| tab.set("preview"),
                        "Preview"
                    }
                    button {
                        r#type: "button",
                        role: "tab",
                        aria_selected: if tab() == "code" { "true" } else { "false" },
                        class: if tab() == "code" {
                            "rounded-md bg-bg px-3 py-1 font-medium text-text shadow-xs ring-1 ring-border/60 transition-[background-color,color,box-shadow] duration-150 ease-out"
                        } else {
                            "rounded-md px-3 py-1 font-medium text-text-muted transition-colors duration-150 ease-out hover:text-text"
                        },
                        onclick: move |_| tab.set("code"),
                        "Code"
                    }
                }
            }
            if tab() == "preview" {
                div { class: "mt-5", {preview} }
            } else {
                div { class: "mt-5",
                    CodeBlock {
                        lang: "rust".to_string(),
                        label: format!("vmux_ui · {title}"),
                        code: code.to_string(),
                        toast: t("toast-code-copied").to_string(),
                    }
                }
            }
        }
    }
}

fn sidebar_groups() -> Vec<SidebarGroup> {
    let item = |slug: &str, label: &str| SidebarItem {
        slug: slug.to_string(),
        icon_slug: None,
        label: label.to_string(),
        nested: false,
    };
    vec![
        SidebarGroup {
            label: Some("Quickstart".to_string()),
            subgroups: vec![SidebarSubgroup {
                label: None,
                icon_slug: None,
                rail: false,
                items: vec![
                    item("quickstart", "Quickstart"),
                    item("theming", "Theming & Tokens"),
                    item("stories", "Stories & Gallery"),
                ],
            }],
        },
        SidebarGroup {
            label: Some("Primitives".to_string()),
            subgroups: vec![SidebarSubgroup {
                label: None,
                icon_slug: None,
                rail: false,
                items: vec![
                    item("button", "Button"),
                    item("badge", "Badge"),
                    item("avatar", "Avatar"),
                    item("card", "Card"),
                    item("kbd", "Kbd & Shortcuts"),
                    item("progress", "Progress & Skeleton"),
                ],
            }],
        },
        SidebarGroup {
            label: Some("Forms".to_string()),
            subgroups: vec![SidebarSubgroup {
                label: None,
                icon_slug: None,
                rail: false,
                items: vec![
                    item("input", "Input & Textarea"),
                    item("switch", "Switch & Checkbox"),
                    item("segmented-control", "Segmented Control"),
                ],
            }],
        },
        SidebarGroup {
            label: Some("Navigation & Feedback".to_string()),
            subgroups: vec![SidebarSubgroup {
                label: None,
                icon_slug: None,
                rail: false,
                items: vec![
                    item("breadcrumbs", "Breadcrumbs"),
                    item("tabs", "Tabs"),
                    item("tree-view", "TreeView"),
                    item("pagination", "Pagination"),
                    item("command-palette", "Command Palette"),
                    item("notice", "Notice & Empty State"),
                ],
            }],
        },
        SidebarGroup {
            label: Some("Data & Viewers".to_string()),
            subgroups: vec![SidebarSubgroup {
                label: None,
                icon_slug: None,
                rail: false,
                items: vec![
                    item("data-table", "DataTable"),
                    item("property-grid", "PropertyGrid"),
                    item("diff-viewer", "DiffViewer"),
                    item("log-viewer", "LogViewer"),
                    item("kanban", "KanbanBoard"),
                    item("timeline", "Timeline"),
                    item("icons", "Line Icons"),
                ],
            }],
        },
    ]
}

#[component]
fn GettingStartedSections() -> Element {
    let tokens = [
        (
            "--background / --foreground",
            "Page canvas and primary copy",
        ),
        (
            "--card / --border",
            "Elevated cards, panels, and hairline dividers",
        ),
        (
            "--primary / --primary-foreground",
            "Primary action buttons and active focus",
        ),
        (
            "--muted / --muted-foreground",
            "Secondary surfaces and subtle metadata",
        ),
        (
            "--control-bg / --control-border",
            "Inputs, textareas, and form controls",
        ),
        (
            "--success / --warning / --destructive / --info",
            "Semantic status badges, notices, and diff tones",
        ),
    ];

    rsx! {
        section { id: "quickstart", "data-ui-section": "quickstart", class: "scroll-mt-24 py-12",
            p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Quickstart" }
            h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                span { "Quickstart · Tailwind v4" }
                SectionAnchorButton { id: "quickstart".to_string() }
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                InlineText { text: "Add `vmux_ui` to your crate, configure `[[assets.tailwind]]` in `vmux.toml`, and import the semantic theme stylesheet alongside Tailwind CSS v4.".to_string() }
            }
            div { class: "mt-5 space-y-4",
                CodeBlock {
                    lang: "toml".to_string(),
                    label: "Cargo.toml".to_string(),
                    code: "[dependencies]\ndioxus = \"0.7\"\nvmux_ui = \"0.0.35\"".to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
                CodeBlock {
                    lang: "toml".to_string(),
                    label: "vmux.toml".to_string(),
                    code: "[[assets.tailwind]]\ndir = \".\"\ninput = \"assets/tailwind.css\"\noutput = \"assets/tailwind.out.css\"".to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
                CodeBlock {
                    lang: "css".to_string(),
                    label: "assets/tailwind.css".to_string(),
                    code: "@import \"vmux_ui/assets/theme.css\";\n@import \"tailwindcss\";\n@source \"./src/**/*.rs\";".to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
            }
        }

        section { id: "theming", "data-ui-section": "theming", class: "scroll-mt-24 py-12",
            p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Quickstart" }
            h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                span { "Theming & Semantic Tokens" }
                SectionAnchorButton { id: "theming".to_string() }
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                InlineText { text: "Call `use_theme()` once in your root page component. Every `vmux_ui` primitive reads semantic `oklch` CSS variables across Light, Dark, and 6 presets—try switching the Theme Picker in the top bar to preview every component on this page live.".to_string() }
            }
            div { class: "mt-5 space-y-4",
                CodeBlock {
                    lang: "rust".to_string(),
                    label: "src/app.rs".to_string(),
                    code: CODE_THEME_RUST.to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
                CodeBlock {
                    lang: "css".to_string(),
                    label: "crates/sdk/vmux_ui/assets/theme.css".to_string(),
                    code: CODE_THEME_CSS.to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
            }
            div { class: "mt-5 overflow-x-auto rounded-xl border border-border bg-surface/60",
                table { class: "w-full border-collapse text-left text-xs sm:text-sm",
                    thead { class: "border-b border-border bg-surface/80 font-mono text-[11px] uppercase tracking-[0.08em] text-text-faint",
                        tr {
                            th { class: "px-4 py-2.5", "Token" }
                            th { class: "px-4 py-2.5", "Role" }
                        }
                    }
                    tbody { class: "divide-y divide-border/70",
                        for (token, role) in tokens {
                            tr { key: "{token}",
                                td { class: "px-4 py-2.5 font-mono text-xs text-text", "{token}" }
                                td { class: "px-4 py-2.5 text-text-muted", "{role}" }
                            }
                        }
                    }
                }
            }
        }

        section { id: "stories", "data-ui-section": "stories", class: "group/try scroll-mt-24 py-12",
            div { class: "flex flex-wrap items-start justify-between gap-4",
                div { class: "min-w-0 flex-1",
                    p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Quickstart" }
                    h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                        span { "Stories & Built-in Gallery" }
                        SectionAnchorButton { id: "stories".to_string() }
                    }
                    p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                        InlineText { text: "Co-locate a `*.stories.ron` file beside any component to register interactive controls and preset states inside `vmux://ui/`.".to_string() }
                    }
                }
                TryInVmuxButton { url: "vmux://ui/".to_string() }
            }
            div { class: "mt-5",
                CodeBlock {
                    lang: "ron".to_string(),
                    label: "crates/sdk/vmux_ui/src/components/button.stories.ron".to_string(),
                    code: "#![enable(implicit_some)]\n(\n    id: \"button\",\n    title: \"Button\",\n    category: \"gallery-category-primitives\",\n    components: [\"Button\", \"IconButton\"],\n    controls: [\"disabled\", \"text\", \"button_variant\", \"button_size\"],\n    defaults: (),\n    presets: [\n        (name: \"Default\", args: ()),\n        (name: \"Disabled\", args: (disabled: true)),\n    ],\n)".to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
            }
        }
    }
}

#[component]
pub fn UiCatalog() -> Element {
    let mut active_slug = use_signal(|| "quickstart".to_string());
    use_section_spy("[data-ui-section]", active_slug);

    rsx! {
        div { id: "top", class: "min-h-screen bg-bg text-text",
            SiteNav {}
            main {
                section { class: "group/try border-b border-border",
                    div { class: "mx-auto max-w-6xl px-6 pb-12 pt-14 sm:pb-14 sm:pt-18",
                        p { class: "font-mono text-xs uppercase tracking-[0.14em] text-text-faint",
                            "{t(\"ui-kicker\")}"
                        }
                        h1 { class: "mt-4 max-w-4xl font-display text-4xl font-semibold tracking-[-0.03em] text-text sm:text-5xl",
                            "{t(\"ui-title\")}"
                        }
                        p { class: "mt-4 max-w-2xl text-base leading-relaxed text-text-muted",
                            "{t(\"ui-subtitle\")}"
                        }
                        div { class: "mt-7 flex flex-wrap items-center gap-3",
                            a {
                                class: "vmux-primary-action action-spring inline-flex items-center gap-2 rounded-full px-5 py-2.5 text-sm font-medium no-underline hover:-translate-y-0.5 active:translate-y-0 active:scale-[0.97]",
                                href: "#quickstart",
                                "Quickstart →"
                            }
                            a {
                                class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                href: "#button",
                                "Component gallery"
                            }
                            a {
                                class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                href: "{localize_href(\"/sdk#design-system\")}",
                                "{t(\"nav-framework\")} →"
                            }
                        }
                    }
                }

                div { class: "mx-auto max-w-6xl px-6 lg:grid lg:grid-cols-[15rem_minmax(0,1fr)] lg:gap-12",
                    DocSidebar {
                        aria_label: "UI Component Library sections".to_string(),
                        groups: sidebar_groups(),
                        active_slug: active_slug(),
                        on_select: move |slug| active_slug.set(slug),
                    }

                    div { class: "min-w-0 divide-y divide-border pb-16",
                        GettingStartedSections {}
                        PrimitivesFormsSections {}
                        NavigationFeedbackSections {}
                        DataViewersSections {}
                    }
                }
            }
            SiteFooter {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_catalog_renders_interactive_controls_without_raw_markdown_backticks() {
        let mut dom = VirtualDom::new(|| {
            rsx! {
                dioxus_primitives::toast::ToastProvider {
                    PrimitivesFormsSections {}
                    NavigationFeedbackSections {}
                    DataViewersSections {}
                }
            }
        });
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains("tabs-close") || html.contains('×'),
            "Tabs showcase must wire on_close so close buttons render"
        );
        assert!(
            html.contains("common-retry") || html.contains("Retry") || html.contains("retry"),
            "ErrorState showcase must wire on_retry so retry action renders"
        );
        for segment in html.split("<p ").skip(1) {
            if let Some((_, after_open)) = segment.split_once('>')
                && let Some((inner, _)) = after_open.split_once("</p>")
            {
                assert!(
                    !inner.contains('`'),
                    "UI catalog <p> rendered raw Markdown backticks instead of InlineText: {inner}"
                );
            }
        }
    }
}
