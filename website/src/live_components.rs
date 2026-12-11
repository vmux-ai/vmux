use dioxus::prelude::*;
use vmux_api::BuiltinIcon;
use vmux_ui::components::avatar::Avatar;
use vmux_ui::components::badge::{Badge, BadgeTone, BadgeVariant};
use vmux_ui::components::breadcrumb::{
    BreadcrumbOption, BreadcrumbOptionIcon, BreadcrumbSelector, BreadcrumbSeparator, Breadcrumbs,
};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::checkbox::Checkbox;
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::switch::Switch;
use vmux_ui::theme::ThemePreset;

fn space_options() -> Vec<BreadcrumbOption> {
    vec![
        BreadcrumbOption {
            label: "Product Release".into(),
            value: "Product Release".into(),
            identity_seed: "product-release".into(),
            icon_url: String::new(),
            icon: None,
        },
        BreadcrumbOption {
            label: "Research".into(),
            value: "Research".into(),
            identity_seed: "research".into(),
            icon_url: String::new(),
            icon: None,
        },
        BreadcrumbOption {
            label: "Vmux Dev".into(),
            value: "Vmux Dev".into(),
            identity_seed: "vmux-dev".into(),
            icon_url: String::new(),
            icon: None,
        },
    ]
}

fn surface_options() -> Vec<BreadcrumbOption> {
    vec![
        BreadcrumbOption {
            label: "Knowledge".into(),
            value: "Knowledge".into(),
            identity_seed: String::new(),
            icon_url: String::new(),
            icon: Some(BuiltinIcon::Brain),
        },
        BreadcrumbOption {
            label: "Code".into(),
            value: "Code".into(),
            identity_seed: String::new(),
            icon_url: String::new(),
            icon: Some(BuiltinIcon::Code),
        },
        BreadcrumbOption {
            label: "Git".into(),
            value: "Git".into(),
            identity_seed: String::new(),
            icon_url: String::new(),
            icon: Some(BuiltinIcon::GitBranch),
        },
        BreadcrumbOption {
            label: "Tasks".into(),
            value: "Tasks".into(),
            identity_seed: String::new(),
            icon_url: String::new(),
            icon: Some(BuiltinIcon::ListTodo),
        },
    ]
}

fn page_options(surface: &str) -> Vec<BreadcrumbOption> {
    let entries: &[(&str, BuiltinIcon)] = match surface {
        "Code" => &[
            ("src/router.rs", BuiltinIcon::Code),
            ("src/cache.rs", BuiltinIcon::Code),
            ("src/main.rs", BuiltinIcon::Code),
        ],
        "Git" => &[
            ("feat/retry-policy", BuiltinIcon::GitBranch),
            ("main", BuiltinIcon::GitCommit),
        ],
        "Tasks" => &[
            ("Sprint 14", BuiltinIcon::ListTodo),
            ("Backlog", BuiltinIcon::ListTodo),
        ],
        _ => &[
            ("workspace-checklist.md", BuiltinIcon::Brain),
            ("lisbon-weekend.md", BuiltinIcon::Brain),
            ("macbook-ai-shortlist.md", BuiltinIcon::Brain),
        ],
    };
    entries
        .iter()
        .map(|(label, icon)| BreadcrumbOption {
            label: (*label).into(),
            value: (*label).into(),
            identity_seed: String::new(),
            icon_url: String::new(),
            icon: Some(*icon),
        })
        .collect()
}

#[component]
pub fn LiveFeatureComponent(name: String, active_step: usize) -> Element {
    let _ = active_step;
    match name.as_str() {
        "header-breadcrumb" => rsx! { HeaderBreadcrumbPreview {} },
        "ui-gallery" => rsx! { UiGalleryPreview {} },
        "themes" => rsx! { ThemesPreview {} },
        _ => rsx! {},
    }
}

#[component]
fn HeaderBreadcrumbPreview() -> Element {
    let mut space = use_signal(|| "Product Release".to_string());
    let mut surface = use_signal(|| "Knowledge".to_string());
    let mut page = use_signal(|| "workspace-checklist.md".to_string());
    let mut active_leaf = use_signal(|| true);
    let mut disabled = use_signal(|| false);

    let spaces = space_options();
    let surfaces = surface_options();
    let pages = page_options(&surface());
    let current_space_opt = spaces
        .iter()
        .find(|o| o.value == space())
        .cloned()
        .unwrap_or_else(|| spaces[0].clone());
    let current_surface_opt = surfaces
        .iter()
        .find(|o| o.value == surface())
        .cloned()
        .unwrap_or_else(|| surfaces[0].clone());

    rsx! {
        div { class: "rounded-2xl border border-border bg-surface/60",
            div { class: "flex min-h-[11rem] items-center justify-center px-6 py-10",
                fieldset { disabled: disabled(), class: "min-w-0",
                    Breadcrumbs {
                        BreadcrumbSelector {
                            label: space(),
                            value: space(),
                            options: spaces,
                            leading: rsx! {
                                BreadcrumbOptionIcon {
                                    option: current_space_opt,
                                    class: "size-4 shrink-0".to_string(),
                                }
                            },
                            onselect: move |next: String| space.set(next),
                        }
                        BreadcrumbSeparator {}
                        BreadcrumbSelector {
                            label: surface(),
                            value: surface(),
                            options: surfaces,
                            leading: rsx! {
                                BreadcrumbOptionIcon {
                                    option: current_surface_opt,
                                    class: "size-3.5 shrink-0".to_string(),
                                }
                            },
                            onselect: move |next: String| {
                                let first_page = page_options(&next)
                                    .first()
                                    .map(|o| o.value.clone())
                                    .unwrap_or_default();
                                surface.set(next);
                                page.set(first_page);
                            },
                        }
                        BreadcrumbSeparator {}
                        BreadcrumbSelector {
                            label: page(),
                            value: page(),
                            active: active_leaf(),
                            options: pages,
                            onselect: move |next: String| page.set(next),
                        }
                    }
                }
            }

            div { class: "flex flex-wrap items-center gap-x-5 gap-y-2 border-t border-border px-5 py-3 text-xs",
                div { class: "flex items-center gap-1.5",
                    span { class: "font-mono text-[11px] text-text-faint", "surface" }
                    for name in ["Knowledge", "Code", "Git", "Tasks"] {
                        Button {
                            key: "{name}",
                            variant: if surface() == name { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| {
                                let first_page = page_options(name)
                                    .first()
                                    .map(|o| o.value.clone())
                                    .unwrap_or_default();
                                surface.set(name.to_string());
                                page.set(first_page);
                            },
                            "{name}"
                        }
                    }
                }
                div { class: "flex items-center gap-1.5",
                    span { class: "font-mono text-[11px] text-text-faint", "active" }
                    Button {
                        variant: if active_leaf() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        size: ButtonSize::Xs,
                        onclick: move |_| active_leaf.set(!active_leaf()),
                        if active_leaf() { "true" } else { "false" }
                    }
                }
                div { class: "flex items-center gap-1.5",
                    span { class: "font-mono text-[11px] text-text-faint", "disabled" }
                    Button {
                        variant: if disabled() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        size: ButtonSize::Xs,
                        onclick: move |_| disabled.set(!disabled()),
                        if disabled() { "true" } else { "false" }
                    }
                }
            }
        }
    }
}

#[component]
fn UiGalleryPreview() -> Element {
    let mut size = use_signal(|| ButtonSize::Md);
    let mut badge_variant = use_signal(|| BadgeVariant::Soft);
    let mut disabled = use_signal(|| false);
    let mut switch_on = use_signal(|| true);
    let mut checked = use_signal(|| true);
    let mut query = use_signal(|| "vmux://ui/".to_string());

    let input_size = if matches!(size(), ButtonSize::Xs | ButtonSize::Sm) {
        InputSize::Sm
    } else {
        InputSize::Md
    };

    rsx! {
        div { class: "rounded-2xl border border-border bg-surface/60",
            div { class: "px-6 py-8",
                fieldset { disabled: disabled(), class: "min-w-0 space-y-5",
                    div { class: "flex flex-wrap items-center gap-2.5",
                        Button { variant: ButtonVariant::Primary, size: size(), "Primary" }
                        Button { variant: ButtonVariant::Secondary, size: size(), "Secondary" }
                        Button { variant: ButtonVariant::Outline, size: size(), "Outline" }
                        Button { variant: ButtonVariant::Ghost, size: size(), "Ghost" }
                        Button { variant: ButtonVariant::Destructive, size: size(), "Destructive" }
                    }

                    div { class: "flex flex-wrap items-center gap-2",
                        Badge { tone: BadgeTone::Primary, variant: badge_variant(), "Primary" }
                        Badge { tone: BadgeTone::Success, variant: badge_variant(), dot: true, "Online" }
                        Badge { tone: BadgeTone::Info, variant: badge_variant(), dot: true, "Synced" }
                        Badge { tone: BadgeTone::Warning, variant: badge_variant(), "Pending" }
                        Badge { tone: BadgeTone::Destructive, variant: badge_variant(), "Error" }
                        Badge { tone: BadgeTone::Neutral, variant: badge_variant(), "Neutral" }
                    }

                    div { class: "flex flex-wrap items-center gap-5",
                        div { class: "w-full max-w-xs",
                            Input {
                                size: input_size,
                                value: query(),
                                placeholder: "Search components...",
                                oninput: move |e: FormEvent| query.set(e.value()),
                            }
                        }
                        label { class: "inline-flex items-center gap-2 text-xs text-text-muted",
                            Switch {
                                checked: Some(switch_on()),
                                disabled: disabled(),
                                on_checked_change: move |next| switch_on.set(next),
                            }
                            span { "Auto-save" }
                        }
                        label { class: "inline-flex items-center gap-2 text-xs text-text-muted",
                            Checkbox {
                                checked: checked(),
                                disabled: disabled(),
                                on_checked_change: move |next| checked.set(next),
                            }
                            span { "Verified" }
                        }
                        div { class: "flex items-center gap-2",
                            Avatar {
                                src: None,
                                seed: "gregor".to_string(),
                                background: String::new(),
                                alt: "Gregor".to_string(),
                                class: "size-7".to_string(),
                            }
                            Avatar {
                                src: None,
                                seed: "product-release".to_string(),
                                background: String::new(),
                                alt: "Product Release".to_string(),
                                class: "size-7".to_string(),
                            }
                        }
                    }
                }
            }

            div { class: "flex flex-wrap items-center gap-x-5 gap-y-2 border-t border-border px-5 py-3 text-xs",
                div { class: "flex items-center gap-1.5",
                    span { class: "font-mono text-[11px] text-text-faint", "size" }
                    for (label, value) in [
                        ("xs", ButtonSize::Xs),
                        ("sm", ButtonSize::Sm),
                        ("md", ButtonSize::Md),
                        ("lg", ButtonSize::Lg),
                    ] {
                        Button {
                            key: "{label}",
                            variant: if size() == value { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| size.set(value),
                            "{label}"
                        }
                    }
                }
                div { class: "flex items-center gap-1.5",
                    span { class: "font-mono text-[11px] text-text-faint", "badge" }
                    for (label, value) in [
                        ("soft", BadgeVariant::Soft),
                        ("outline", BadgeVariant::Outline),
                        ("solid", BadgeVariant::Solid),
                    ] {
                        Button {
                            key: "{label}",
                            variant: if badge_variant() == value { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| badge_variant.set(value),
                            "{label}"
                        }
                    }
                }
                div { class: "flex items-center gap-1.5",
                    span { class: "font-mono text-[11px] text-text-faint", "disabled" }
                    Button {
                        variant: if disabled() { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                        size: ButtonSize::Xs,
                        onclick: move |_| disabled.set(!disabled()),
                        if disabled() { "true" } else { "false" }
                    }
                }
            }
        }
    }
}

#[component]
fn ThemesPreview() -> Element {
    let mut mode = use_signal(|| "light");
    let mut preset = use_signal(|| ThemePreset::StudioDusk);
    let mut switch_on = use_signal(|| true);
    let mut checked = use_signal(|| true);
    let mut filter = use_signal(|| "appearance.preset".to_string());

    let preset_id = preset().as_str();

    rsx! {
        div { class: "overflow-hidden rounded-2xl border border-border bg-surface/60",
            div {
                class: "vmux-theme-scope bg-[var(--background)] px-6 py-8 text-[var(--foreground)] transition-colors",
                "data-theme": mode(),
                "data-preset": preset_id,
                div { class: "mx-auto max-w-xl rounded-xl border border-border bg-card p-5 shadow-xs",
                    div { class: "flex flex-wrap items-center justify-between gap-3",
                        div { class: "flex items-center gap-2.5",
                            Avatar {
                                src: None,
                                seed: preset_id.to_string(),
                                background: String::new(),
                                alt: preset_id.to_string(),
                                class: "size-7".to_string(),
                            }
                            div {
                                p { class: "text-sm font-medium text-foreground", "{preset_id}" }
                                p { class: "font-mono text-[11px] text-muted-foreground", "mode={mode()}" }
                            }
                        }
                        div { class: "flex items-center gap-1.5",
                            Badge { tone: BadgeTone::Success, dot: true, "Live tokens" }
                            Badge { tone: BadgeTone::Info, "oklch" }
                        }
                    }

                    div { class: "mt-4 flex flex-wrap items-center gap-3",
                        div { class: "min-w-[12rem] flex-1",
                            Input {
                                size: InputSize::Sm,
                                value: filter(),
                                placeholder: "Filter tokens...",
                                oninput: move |e: FormEvent| filter.set(e.value()),
                            }
                        }
                        Switch {
                            checked: Some(switch_on()),
                            on_checked_change: move |next| switch_on.set(next),
                        }
                        Checkbox {
                            checked: checked(),
                            on_checked_change: move |next| checked.set(next),
                        }
                    }

                    div { class: "mt-4 flex flex-wrap items-center gap-2",
                        Button { variant: ButtonVariant::Primary, size: ButtonSize::Sm, "Apply theme" }
                        Button { variant: ButtonVariant::Secondary, size: ButtonSize::Sm, "Reset" }
                        Button { variant: ButtonVariant::Outline, size: ButtonSize::Sm, "Preview" }
                    }
                }
            }

            div { class: "flex flex-wrap items-center gap-x-5 gap-y-2 border-t border-border px-5 py-3 text-xs",
                div { class: "flex items-center gap-1.5",
                    span { class: "font-mono text-[11px] text-text-faint", "mode" }
                    for value in ["light", "dark"] {
                        Button {
                            key: "{value}",
                            variant: if mode() == value { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                            size: ButtonSize::Xs,
                            onclick: move |_| mode.set(value),
                            "{value}"
                        }
                    }
                }
                div { class: "flex flex-wrap items-center gap-1.5",
                    span { class: "font-mono text-[11px] text-text-faint", "preset" }
                    for item in ThemePreset::ALL {
                        {
                            let swatch = item.swatch();
                            let [r, g, b] = swatch.accent;
                            rsx! {
                                Button {
                                    key: "{swatch.id}",
                                    variant: if preset() == item { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                    size: ButtonSize::Xs,
                                    onclick: move |_| preset.set(item),
                                    span {
                                        class: "inline-block size-2 rounded-full",
                                        style: "background: rgb({r}, {g}, {b})",
                                    }
                                    "{swatch.id}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn render_live(name: &'static str) -> String {
        let mut dom = VirtualDom::new_with_props(
            LiveFeatureComponent,
            LiveFeatureComponentProps {
                name: name.to_string(),
                active_step: 0,
            },
        );
        dom.rebuild_in_place();
        dioxus_ssr::render(&dom)
    }

    #[test]
    fn live_component_previews_render_real_vmux_ui_controls() {
        let breadcrumb = render_live("header-breadcrumb");
        assert!(breadcrumb.contains("Product Release"));
        assert!(breadcrumb.contains("workspace-checklist.md"));

        let gallery = render_live("ui-gallery");
        assert!(gallery.contains("Primary"));
        assert!(gallery.contains("Destructive"));
        assert!(gallery.contains("role=\"switch\""));
        assert!(gallery.contains("role=\"checkbox\""));

        let themes = render_live("themes");
        assert!(themes.contains("vmux-theme-scope"));
        assert!(themes.contains("data-preset=\"studio-dusk\""));
        assert!(themes.contains("sakura"));
        assert!(themes.contains("ocean"));
    }
}
