use dioxus::prelude::*;
use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};

use crate::hooks::use_section_spy;
use crate::i18n::{localize_href, t};
use crate::mdx::render::InlineText;
use crate::sdk::CodeBlock;
use crate::sidebar::{DocSidebar, SidebarGroup, SidebarItem, SidebarSubgroup};
use crate::site::{SectionAnchorButton, SiteFooter, SiteNav, TryInVmuxButton};

use self::data::DataViewersSections;
pub use self::desktop::UiDesktopGallery;
use self::extended::ExtendedParitySections;
use self::forms::FormsSections;
use self::guides::DesignSystemGuidesSections;
use self::navigation::NavigationLayoutSections;
use self::overlays::OverlaysFeedbackSections;
use self::parity::ParityAdvancedSections;
use self::primitives::PrimitivesSections;

mod agent_logos;
mod data;
mod desktop;
mod extended;
mod forms;
mod guides;
mod navigation;
mod overlays;
mod parity;
mod primitives;
mod storybook;

const CODE_QUICKSTART_CARGO: &str = "[dependencies]\ndioxus = \"0.7\"\nvmux_ui = \"0.0.35\"";

const CODE_QUICKSTART_VMUX: &str = "[[assets.tailwind]]\ndir = \".\"\ninput = \"assets/tailwind.css\"\noutput = \"assets/tailwind.out.css\"";

const CODE_QUICKSTART_CSS: &str =
    "@import \"vmux_ui/assets/theme.css\";\n@import \"tailwindcss\";\n@source \"./src/**/*.rs\";";

const CODE_STORY_RON: &str = "#![enable(implicit_some)]\n(\n    id: \"button\",\n    title: \"Button\",\n    category: \"gallery-category-primitives\",\n    components: [\"Button\", \"IconButton\"],\n    controls: [\"disabled\", \"text\", \"button_variant\", \"button_size\"],\n    defaults: (),\n    presets: [\n        (name: \"Default\", args: ()),\n        (name: \"Disabled\", args: (disabled: true)),\n    ],\n)";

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
                SegmentedControl {
                    active: tab().to_string(),
                    items: vec![
                        SegmentedControlItem {
                            id: "preview".into(),
                            label: "Preview".into(),
                            icon: None,
                        },
                        SegmentedControlItem {
                            id: "code".into(),
                            label: "Code".into(),
                            icon: None,
                        },
                    ],
                    onselect: move |next: String| {
                        tab.set(if next == "code" { "code" } else { "preview" });
                    },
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

const SIDEBAR_SECTIONS: &[(&str, &[(&str, &str)])] = &[
    (
        "Guides",
        &[
            ("quickstart", "Quickstart"),
            ("theming", "Tokens"),
            ("stories", "Stories"),
            ("design-principles", "Principles"),
            ("preset-matrix", "Presets"),
            ("typography", "Typography"),
            ("elevation", "Elevation"),
            ("accessibility", "Accessibility"),
        ],
    ),
    (
        "Primitives",
        &[
            ("button", "Button"),
            ("icon-button", "IconButton"),
            ("badge", "Badge"),
            ("avatar", "Avatar"),
            ("card", "Card"),
            ("section-card", "SectionCard"),
            ("separator", "Separator"),
            ("kbd", "Kbd"),
            ("progress", "Progress"),
            ("task-steps", "TaskSteps"),
            ("skeleton", "Skeleton"),
            ("copy-button", "CopyButton"),
        ],
    ),
    (
        "Forms",
        &[
            ("input", "Input"),
            ("textarea", "Textarea"),
            ("select", "SelectField"),
            ("form-field", "FormField"),
            ("switch", "Switch"),
            ("checkbox", "Checkbox"),
            ("radio-group", "RadioGroup"),
            ("slider", "Slider"),
            ("segmented-control", "SegmentedControl"),
            ("inline-edit", "InlineEdit"),
        ],
    ),
    (
        "Overlays",
        &[
            ("accordion", "Accordion"),
            ("popover", "Popover"),
            ("tooltip", "Tooltip"),
            ("dialog", "Dialog"),
            ("alert-dialog", "AlertDialog"),
            ("action-menu", "ActionMenu"),
        ],
    ),
    (
        "Feedback",
        &[
            ("toast", "ToastStack"),
            ("notice", "Notice"),
            ("empty-state", "EmptyState"),
            ("error-state", "ErrorState"),
        ],
    ),
    (
        "Navigation",
        &[
            ("breadcrumbs", "Breadcrumbs"),
            ("tabs", "Tabs"),
            ("tree-view", "TreeView"),
            ("pagination", "Pagination"),
            ("split-pane", "SplitPane"),
            ("command-palette", "CommandPalette"),
        ],
    ),
    (
        "Controls",
        &[
            ("drawer", "Drawer"),
            ("combobox", "Combobox"),
            ("number-field", "NumberField"),
            ("toggle-group", "ToggleGroup"),
            ("hover-card", "HoverCard"),
            ("scroll-area", "ScrollArea"),
            ("tag", "Tag"),
            ("meter", "Meter"),
            ("context-menu", "ContextMenu"),
            ("markdown-view", "MarkdownView"),
            ("date-picker", "DatePicker"),
            ("otp-input", "OtpInput"),
            ("range-slider", "RangeSlider"),
            ("menu-items", "Menus"),
        ],
    ),
    (
        "Data",
        &[
            ("data-table", "DataTable"),
            ("property-grid", "PropertyGrid"),
            ("diff-viewer", "DiffViewer"),
            ("log-viewer", "LogViewer"),
            ("kanban", "KanbanBoard"),
            ("timeline", "Timeline"),
        ],
    ),
    (
        "Icons",
        &[("icons", "Line Icons"), ("agent-logos", "ACP Agent Logos")],
    ),
];

fn sidebar_groups() -> Vec<SidebarGroup> {
    SIDEBAR_SECTIONS
        .iter()
        .map(|(label, entries)| SidebarGroup {
            label: Some((*label).to_string()),
            subgroups: vec![SidebarSubgroup {
                label: None,
                icon_slug: None,
                rail: false,
                items: entries
                    .iter()
                    .map(|(slug, name)| SidebarItem {
                        slug: (*slug).to_string(),
                        icon_slug: None,
                        label: (*name).to_string(),
                        nested: false,
                    })
                    .collect(),
            }],
        })
        .collect()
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
                    code: CODE_QUICKSTART_CARGO.to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
                CodeBlock {
                    lang: "toml".to_string(),
                    label: "vmux.toml".to_string(),
                    code: CODE_QUICKSTART_VMUX.to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
                CodeBlock {
                    lang: "css".to_string(),
                    label: "assets/tailwind.css".to_string(),
                    code: CODE_QUICKSTART_CSS.to_string(),
                    toast: t("toast-code-copied").to_string(),
                }
            }
        }

        section { id: "theming", "data-ui-section": "theming", class: "scroll-mt-24 py-12",
            p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Guides" }
            h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                span { "Semantic Tokens" }
                SectionAnchorButton { id: "theming".to_string() }
            }
            p { class: "mt-2 max-w-2xl text-sm leading-relaxed text-text-muted",
                InlineText { text: "Call `use_theme()` once in your root page component. Every `vmux_ui` primitive reads a parametric 12-step `oklch` neutral ramp plus 3-step semantic accent ramps across Light, Dark, and 6 presets—switch the Theme Picker in the top bar to inspect live tokens below.".to_string() }
            }
            div { class: "mt-5 space-y-4 rounded-2xl border border-border bg-surface/60 p-5",
                div {
                    div { class: "mb-2 flex items-center justify-between text-xs",
                        span { class: "font-medium text-text", "Neutral ramp (OKLCH)" }
                        span { class: "font-mono text-[11px] text-text-faint", "--gray-1 .. --gray-12" }
                    }
                    div { class: "grid grid-cols-6 gap-2 sm:grid-cols-12",
                        for step in 1..=12 {
                            div { key: "gray-{step}", class: "flex flex-col items-center gap-1.5",
                                div {
                                    class: "h-9 w-full rounded-lg ring-1 ring-inset ring-border",
                                    style: "background:var(--gray-{step});",
                                }
                                span { class: "font-mono text-[10px] text-text-faint", "{step}" }
                            }
                        }
                    }
                }
                div { class: "border-t border-border-subtle pt-4",
                    div { class: "mb-2 flex items-center justify-between text-xs",
                        span { class: "font-medium text-text", "Semantic accent ramps" }
                        span { class: "font-mono text-[11px] text-text-faint", "bg / border / fg" }
                    }
                    div { class: "grid grid-cols-2 gap-2 sm:grid-cols-5",
                        for (name, bg_var, border_var, fg_var) in [
                            ("primary", "var(--primary-bg)", "var(--primary-border)", "var(--primary)"),
                            ("success", "var(--success-bg)", "var(--success-border)", "var(--success)"),
                            ("info", "var(--info-bg)", "var(--info-border)", "var(--info)"),
                            ("warning", "var(--warning-bg)", "var(--warning-border)", "var(--warning)"),
                            ("destructive", "var(--destructive-bg)", "var(--destructive-border)", "var(--destructive)"),
                        ] {
                            div {
                                key: "sem-{name}",
                                class: "flex items-center gap-2 rounded-lg border px-2.5 py-2",
                                style: "background:{bg_var};border-color:{border_var};",
                                span {
                                    class: "size-3 shrink-0 rounded-full",
                                    style: "background:{fg_var};",
                                }
                                span {
                                    class: "truncate font-mono text-[11px] font-medium",
                                    style: "color:{fg_var};",
                                    "{name}"
                                }
                            }
                        }
                    }
                }
                div { class: "grid gap-2.5 border-t border-border/70 pt-4 sm:grid-cols-2",
                    for (title, detail) in [
                        ("Surface hierarchy", "Lighter = forward in both Light and Dark: recessed canvas (`--background`), elevated forward cards (`--card`), pure floating overlays (`--popover`), and frosted chrome (`--shell-surface`)."),
                        ("Alpha hairlines", "Use translucent `--border` and `--control-border` tokens instead of opaque grey strokes."),
                        ("Zero-shift motion", "Keep font weight constant across active states and slide indicators with `cubic-bezier(0.22, 1, 0.36, 1)`."),
                        ("Keyboard-first focus", "Show rings only on `:focus-visible` so pointer clicks stay clean without losing keyboard accessibility."),
                    ] {
                        div { key: "{title}", class: "rounded-xl border border-border/70 bg-bg/70 p-3",
                            div { class: "text-xs font-semibold text-text", "{title}" }
                            p { class: "mt-1 text-xs leading-relaxed text-text-muted",
                                InlineText { text: detail.to_string() }
                            }
                        }
                    }
                }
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
                    p { class: "font-mono text-[11px] uppercase tracking-[0.12em] text-text-faint", "Guides" }
                    h2 { class: "group/heading mt-1 flex items-center gap-2 text-2xl font-semibold tracking-[-0.02em] text-text",
                        span { "Component Stories" }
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
                    code: CODE_STORY_RON.to_string(),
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
                                "Components"
                            }
                            a {
                                class: "action-spring rounded-full border border-border-strong bg-surface/60 px-4 py-2.5 text-sm font-medium text-text no-underline hover:border-text-muted hover:bg-surface",
                                href: "{localize_href(\"/ui/desktop\")}",
                                "Vmux Desktop Gallery →"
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
                        DesignSystemGuidesSections {}
                        PrimitivesSections {}
                        FormsSections {}
                        OverlaysFeedbackSections {}
                        NavigationLayoutSections {}
                        ParityAdvancedSections {}
                        ExtendedParitySections {}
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
    use std::collections::HashSet;

    use super::*;

    #[test]
    fn ui_catalog_renders_interactive_controls_without_raw_markdown_backticks() {
        let mut dom = VirtualDom::new(|| {
            rsx! {
                dioxus_primitives::toast::ToastProvider {
                    DesignSystemGuidesSections {}
                    PrimitivesSections {}
                    FormsSections {}
                    OverlaysFeedbackSections {}
                    NavigationLayoutSections {}
                    ParityAdvancedSections {}
                    ExtendedParitySections {}
                    DataViewersSections {}
                }
            }
        });
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(
            !html.contains("id=\"playground\""),
            "standalone #playground section should not exist; controls belong inline per component"
        );
        assert!(
            html.contains("id=\"button\"")
                && html.contains("Deploy release")
                && html.contains("Controls"),
            "Button section must render inline Storybook controls"
        );
        for src in [
            include_str!("ui_catalog/primitives.rs"),
            include_str!("ui_catalog/forms.rs"),
            include_str!("ui_catalog/overlays.rs"),
            include_str!("ui_catalog/navigation.rs"),
            include_str!("ui_catalog/parity.rs"),
            include_str!("ui_catalog/extended.rs"),
            include_str!("ui_catalog/data.rs"),
        ] {
            for chunk in src.split("const CODE_").skip(1) {
                let snippet = chunk.split("\";").next().unwrap_or(chunk);
                assert!(
                    snippet.contains("#[component]"),
                    "every CODE_* snippet must be a self-contained #[component] example: {snippet}"
                );
            }
        }
        assert!(
            !html.contains("tabs-close") && html.contains('×'),
            "Tabs showcase must render translated close buttons without raw Fluent keys"
        );
        assert!(
            !html.contains("common-retry") && html.contains("Retry"),
            "ErrorState showcase must render translated Retry label without raw Fluent keys"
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

    #[test]
    fn avatar_showcase_renders_all_four_components_with_distinct_colors() {
        let mut dom = VirtualDom::new(|| {
            rsx! {
                dioxus_primitives::toast::ToastProvider {
                    PrimitivesSections {}
                }
            }
        });
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        let (_, after_avatar) = html
            .split_once("data-ui-section=\"avatar\"")
            .expect("missing avatar section");
        let (avatar_section, _) = after_avatar
            .split_once("</section>")
            .expect("unterminated avatar section");

        for expected in [
            "Avatar",
            "ProviderThumbnail",
            "Identicon",
            "IdentityOrb",
            "Mistral Vibe",
            "Claude",
            "Codex",
            "Gemini",
        ] {
            assert!(
                avatar_section.contains(expected),
                "avatar section missing {expected}"
            );
        }

        let colors: Vec<&str> = avatar_section
            .split("--avatar-background:")
            .skip(1)
            .map(|part| part.split(['"', ';']).next().unwrap_or_default())
            .collect();
        assert_eq!(colors.len(), 5, "expected 5 Avatar swatches: {colors:?}");
        let unique: HashSet<&str> = colors.iter().copied().collect();
        assert_eq!(
            unique.len(),
            5,
            "Avatar swatches must have 5 distinct colors: {colors:?}"
        );

        let identicon_count = avatar_section.matches("data:image/svg+xml;base64,").count();
        assert_eq!(
            identicon_count, 8,
            "expected 4 Identicon + 4 IdentityOrb SVG data URIs"
        );
    }
}
