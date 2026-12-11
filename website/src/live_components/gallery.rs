use dioxus::prelude::*;
use vmux_ui::components::avatar::Avatar;
use vmux_ui::components::badge::{Badge, BadgeTone, BadgeVariant};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::checkbox::Checkbox;
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::switch::Switch;
use vmux_ui::i18n::Locale as VmuxLocale;
use vmux_ui::theme::ThemePreset;

#[component]
pub(super) fn UiGalleryPreview() -> Element {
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
pub(super) fn ThemesPreview() -> Element {
    let mut mode = use_signal(|| "light");
    let mut preset = use_signal(|| ThemePreset::StudioDusk);
    let mut switch_on = use_signal(|| true);
    let mut checked = use_signal(|| true);
    let mut filter = use_signal(|| "appearance.preset".to_string());
    let mut status = use_signal(|| "Live tokens".to_string());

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
                            Badge { tone: BadgeTone::Success, dot: true, "{status()}" }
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
                        Button {
                            variant: ButtonVariant::Primary,
                            size: ButtonSize::Sm,
                            onclick: move |_| status.set(format!("Applied {}", preset().as_str())),
                            "Apply theme"
                        }
                        Button {
                            variant: ButtonVariant::Secondary,
                            size: ButtonSize::Sm,
                            onclick: move |_| {
                                mode.set("light");
                                preset.set(ThemePreset::StudioDusk);
                                filter.set("appearance.preset".to_string());
                                status.set("Reset to defaults".to_string());
                            },
                            "Reset"
                        }
                        Button {
                            variant: ButtonVariant::Outline,
                            size: ButtonSize::Sm,
                            onclick: move |_| {
                                let next = if mode() == "light" { "dark" } else { "light" };
                                mode.set(next);
                                status.set(format!("Previewing {next}"));
                            },
                            "Preview"
                        }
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

#[component]
pub(super) fn LocalizationPreview() -> Element {
    let initial_tag = crate::i18n::current_locale().code().to_string();
    let mut active_tag = use_signal(move || initial_tag.clone());
    let mut query = use_signal(String::new);
    let mut saved = use_signal(|| false);

    let current_tag = active_tag();
    let locale = VmuxLocale::from(current_tag.as_str());
    let is_rtl =
        crate::i18n::Locale::from_tag(locale.as_str()).is_some_and(crate::i18n::Locale::is_rtl);
    let dir = if is_rtl { "rtl" } else { "ltr" };
    let locales: Vec<VmuxLocale> = VmuxLocale::available().collect();
    let surface_labels = [
        locale.translate("start-title"),
        locale.translate("spaces-title"),
        locale.translate("layout-bookmark"),
        locale.translate("command-terminal"),
        locale.translate("shortcuts-title"),
        locale.translate("settings-title"),
    ];

    rsx! {
        div { class: "overflow-hidden rounded-2xl border border-border bg-surface/60",
            div { class: "bg-bg/70 px-6 py-8",
                div {
                    dir: "{dir}",
                    lang: "{locale.as_str()}",
                    class: "mx-auto max-w-xl rounded-xl border border-border bg-card p-5 shadow-xs",
                    div { class: "flex flex-wrap items-center justify-between gap-3",
                        div {
                            p { class: "text-xs text-muted-foreground",
                                "{locale.translate(\"schema-language\")}"
                            }
                            p { class: "mt-0.5 text-sm font-semibold text-foreground",
                                "{locale.name()}"
                            }
                        }
                        div { class: "flex items-center gap-1.5",
                            Badge { tone: BadgeTone::Info, "{locale.as_str()}" }
                            Badge {
                                tone: if is_rtl { BadgeTone::Primary } else { BadgeTone::Neutral },
                                if is_rtl { "RTL" } else { "LTR" }
                            }
                            if saved() {
                                Badge { tone: BadgeTone::Success, dot: true,
                                    "{locale.translate(\"settings-saved\")}"
                                }
                            }
                        }
                    }

                    div { class: "mt-4",
                        Input {
                            size: InputSize::Sm,
                            value: query(),
                            placeholder: locale.translate("command-new-tab-placeholder"),
                            oninput: move |e: FormEvent| query.set(e.value()),
                        }
                    }

                    div { class: "mt-4 flex flex-wrap items-center gap-1.5",
                        for label in surface_labels {
                            Badge {
                                key: "{label}",
                                tone: BadgeTone::Neutral,
                                variant: BadgeVariant::Outline,
                                "{label}"
                            }
                        }
                    }

                    div { class: "mt-4 flex flex-wrap items-center justify-between gap-3 border-t border-border/70 pt-3.5",
                        p { class: "text-xs text-muted-foreground",
                            "{locale.translate(\"start-tagline\")}"
                        }
                        div { class: "flex items-center gap-2",
                            Button {
                                variant: ButtonVariant::Primary,
                                size: ButtonSize::Sm,
                                onclick: move |_| saved.set(true),
                                "{locale.translate(\"common-save\")}"
                            }
                            Button {
                                variant: ButtonVariant::Secondary,
                                size: ButtonSize::Sm,
                                onclick: move |_| {
                                    active_tag.set(crate::i18n::current_locale().code().to_string());
                                    query.set(String::new());
                                    saved.set(false);
                                },
                                "{locale.translate(\"common-reset\")}"
                            }
                        }
                    }
                }
            }

            div { class: "flex flex-wrap items-center gap-1.5 border-t border-border px-5 py-3 text-xs",
                span { class: "mr-1 font-mono text-[11px] text-text-faint", "locale" }
                for item in locales {
                    {
                        let tag = item.as_str().to_string();
                        let selected = tag == current_tag;
                        let name = item.name().to_string();
                        rsx! {
                            Button {
                                key: "{tag}",
                                variant: if selected { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                onclick: move |_| {
                                    active_tag.set(tag.clone());
                                    saved.set(false);
                                },
                                "{name}"
                            }
                        }
                    }
                }
            }
        }
    }
}
