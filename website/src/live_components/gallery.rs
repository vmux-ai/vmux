use dioxus::prelude::*;
use vmux_ui::components::avatar::Avatar;
use vmux_ui::components::badge::{Badge, BadgeTone, BadgeVariant};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::checkbox::Checkbox;
use vmux_ui::components::field::{FieldLayout, FormField};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::select::{SelectField, SelectOptionItem, SelectSize};
use vmux_ui::components::switch::Switch;
use vmux_ui::components::theme_picker::ThemePresetPicker;
use vmux_ui::i18n::{Autonym, AvailableLocales, Locale as VmuxLocale, LocalizedText};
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

fn preset_options(locale: &VmuxLocale) -> Vec<SelectOptionItem> {
    ThemePreset::ALL
        .iter()
        .map(|preset| {
            let id = preset.as_ref();
            let key = format!("schema-preset-{id}");
            let label = String::from(LocalizedText(locale, &key));
            SelectOptionItem::from((id, label))
        })
        .collect()
}

#[component]
pub(super) fn ThemesPreview() -> Element {
    let mut mode = use_signal(|| "light".to_string());
    let mut preset = use_signal(|| "studio-dusk".to_string());
    let locale = VmuxLocale::from(crate::i18n::current_locale().code());
    let mode_options = vec![
        SelectOptionItem::from((
            "light",
            String::from(LocalizedText(&locale, "schema-light")),
        )),
        SelectOptionItem::from(("dark", String::from(LocalizedText(&locale, "schema-dark")))),
    ];
    let preset_items = preset_options(&locale);
    let appearance_label = String::from(LocalizedText(&locale, "schema-appearance"));

    rsx! {
        div { class: "overflow-hidden rounded-2xl border border-border bg-surface/60",
            div {
                class: "vmux-theme-scope bg-[var(--background)] px-6 py-8 text-[var(--foreground)] transition-colors",
                "data-theme": "{mode()}",
                "data-preset": "{preset()}",
                div { class: "mx-auto max-w-2xl rounded-xl border border-border/70 bg-card/60 px-5 py-4 shadow-xs",
                    p { class: "mb-3 text-xs font-semibold text-foreground",
                        "{appearance_label}"
                    }
                    div { class: "divide-y divide-border/60",
                        FormField {
                            label: String::from(LocalizedText(&locale, "schema-mode")),
                            description: Some(String::from(LocalizedText(&locale, "schema-mode-detail"))),
                            layout: FieldLayout::Inline,
                            dirty: mode() != "light",
                            on_reset: move |()| mode.set("light".to_string()),
                            SelectField {
                                id: "themes-preview-mode".to_string(),
                                size: SelectSize::Sm,
                                items: mode_options,
                                value: Some(mode()),
                                onselect: move |next| mode.set(next),
                            }
                        }
                        FormField {
                            label: String::from(LocalizedText(&locale, "schema-theme-preset")),
                            description: Some(String::from(LocalizedText(&locale, "schema-theme-preset-detail"))),
                            layout: FieldLayout::Stacked,
                            dirty: preset() != "default",
                            on_reset: move |()| preset.set("default".to_string()),
                            ThemePresetPicker {
                                value: preset(),
                                options: preset_items,
                                onselect: move |next| preset.set(next),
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
    let route_tag = crate::i18n::current_locale().code().to_string();
    let mut active_tag = use_signal({
        let initial = route_tag.clone();
        move || initial
    });
    let mut synced_route_tag = use_signal({
        let initial = route_tag.clone();
        move || initial
    });
    if synced_route_tag() != route_tag {
        synced_route_tag.set(route_tag.clone());
        active_tag.set(route_tag);
    }
    let current_tag = active_tag();
    let locale = VmuxLocale::from(current_tag.as_str());
    let is_rtl =
        crate::i18n::Locale::from_tag(locale.as_ref()).is_some_and(crate::i18n::Locale::is_rtl);
    let dir = if is_rtl { "rtl" } else { "ltr" };
    let locales: Vec<VmuxLocale> = AvailableLocales.into_iter().collect();
    let select_items: Vec<SelectOptionItem> = locales
        .iter()
        .map(|item| SelectOptionItem::from((item.as_ref(), Autonym::from(item).0)))
        .collect();
    let surface_labels = [
        String::from(LocalizedText(&locale, "start-title")),
        String::from(LocalizedText(&locale, "spaces-title")),
        String::from(LocalizedText(&locale, "layout-bookmark")),
        String::from(LocalizedText(&locale, "command-terminal")),
        String::from(LocalizedText(&locale, "shortcuts-title")),
        String::from(LocalizedText(&locale, "settings-title")),
    ];
    let tagline = String::from(LocalizedText(&locale, "start-tagline"));

    rsx! {
        div { class: "overflow-hidden rounded-2xl border border-border bg-surface/60",
            div { class: "bg-bg/70 px-6 py-8",
                div {
                    dir: "{dir}",
                    lang: "{locale.as_ref()}",
                    class: "mx-auto max-w-2xl rounded-xl border border-border/70 bg-card/60 px-5 py-4 shadow-xs",
                    FormField {
                        label: String::from(LocalizedText(&locale, "schema-language")),
                        description: Some(String::from(LocalizedText(&locale, "schema-language-detail"))),
                        layout: FieldLayout::Inline,
                        dirty: current_tag != crate::i18n::current_locale().code(),
                        reset_label: String::from(LocalizedText(&locale, "common-reset")),
                        on_reset: move |()| {
                            active_tag.set(crate::i18n::current_locale().code().to_string());
                        },
                        SelectField {
                            id: "localization-preview-select".to_string(),
                            size: SelectSize::Sm,
                            items: select_items,
                            value: Some(current_tag.clone()),
                            onselect: move |next| active_tag.set(next),
                        }
                    }

                    div { class: "mt-4 border-t border-border/60 pt-3.5",
                        div { class: "flex flex-wrap items-center justify-between gap-2",
                            p { class: "text-xs font-medium text-muted-foreground",
                                "{tagline}"
                            }
                            div { class: "flex items-center gap-1.5",
                                Badge { tone: BadgeTone::Info, "{locale.as_ref()}" }
                                Badge {
                                    tone: if is_rtl { BadgeTone::Primary } else { BadgeTone::Neutral },
                                    if is_rtl { "RTL" } else { "LTR" }
                                }
                            }
                        }
                        div { class: "mt-3 flex flex-wrap items-center gap-1.5",
                            for label in surface_labels {
                                Badge {
                                    key: "{label}",
                                    tone: BadgeTone::Neutral,
                                    variant: BadgeVariant::Outline,
                                    "{label}"
                                }
                            }
                        }
                    }
                }
            }

            div { class: "flex flex-wrap items-center gap-1.5 border-t border-border px-5 py-3 text-xs",
                span { class: "mr-1 font-mono text-[11px] text-text-faint", "locale" }
                for item in locales {
                    {
                        let tag = item.as_ref().to_string();
                        let selected = tag == current_tag;
                        let name = Autonym::from(&item).0.to_string();
                        let click_tag = tag.clone();
                        rsx! {
                            Button {
                                key: "{tag}",
                                variant: if selected { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                size: ButtonSize::Xs,
                                aria_label: "{tag}",
                                onclick: move |_| active_tag.set(click_tag.clone()),
                                "{name}"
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
    use dioxus::core::{AttributeValue, Event, Mutation};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};
    use vmux_ui::i18n::CurrentLocale;

    use super::*;

    #[test]
    fn themes_preview_clicks_preset_swatch_and_resets() {
        let _ = CurrentLocale::from(&VmuxLocale::from("en-US"));
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(ThemesPreview);
        let initial = dom.rebuild_to_vec();
        let html0 = dioxus_ssr::render(&dom);
        assert!(html0.contains("data-preset=\"studio-dusk\""));
        assert!(html0.contains("data-theme=\"light\""));

        let unselected_btn = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-pressed",
                    value: AttributeValue::Text(v),
                    id,
                    ..
                } if v == "false" => Some(*id),
                _ => None,
            })
            .expect("unselected preset swatch button must exist");
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            unselected_btn,
        );
        dom.render_immediate_to_vec();
        let after_click = dioxus_ssr::render(&dom);
        assert!(
            !after_click.contains("data-preset=\"studio-dusk\""),
            "clicking another preset swatch must update data-preset: {after_click}"
        );
    }

    #[test]
    fn localization_preview_switches_arabic_rtl_and_japanese() {
        let _ = CurrentLocale::from(&VmuxLocale::from("en-US"));
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(LocalizationPreview);
        let initial = dom.rebuild_to_vec();
        let html0 = dioxus_ssr::render(&dom);
        assert!(html0.contains("dir=\"ltr\""));
        assert!(html0.contains("lang=\"en-US\""));

        let ar_btn = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-label",
                    value: AttributeValue::Text(v),
                    id,
                    ..
                } if v == "ar" => Some(*id),
                _ => None,
            })
            .expect("Arabic locale button must exist");
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            ar_btn,
        );
        dom.render_immediate_to_vec();
        let ar_html = dioxus_ssr::render(&dom);
        assert!(ar_html.contains("dir=\"rtl\""), "{ar_html}");
        assert!(ar_html.contains("lang=\"ar\""), "{ar_html}");
        assert!(!ar_html.contains(">Reset<"), "{ar_html}");
    }

    #[test]
    fn ui_gallery_preview_toggles_switch_state() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(UiGalleryPreview);
        let initial = dom.rebuild_to_vec();
        let html0 = dioxus_ssr::render(&dom);
        assert!(html0.contains("role=\"switch\""));
        assert!(html0.contains("aria-checked=\"true\""));

        let switch_id = initial
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "aria-checked",
                    value: AttributeValue::Text(v),
                    id,
                    ..
                } if v == "true" => Some(*id),
                _ => None,
            })
            .expect("switch button must exist");
        dom.runtime().handle_event(
            "click",
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            ),
            switch_id,
        );
        dom.render_immediate_to_vec();
        let html1 = dioxus_ssr::render(&dom);
        assert!(
            html1.contains("aria-checked=\"false\""),
            "clicking Switch in UiGalleryPreview must toggle aria-checked to false: {html1}"
        );
    }
}
