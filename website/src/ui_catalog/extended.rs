use dioxus::prelude::*;
use vmux_ui::components::date_picker::{DatePicker, DateValue};
use vmux_ui::components::dropdown::MenuSeparator;
use vmux_ui::components::menu_items::{MenuCheckboxItem, MenuRadioItem, MenuSubmenu};
use vmux_ui::components::otp_input::OtpInput;
use vmux_ui::components::slider::RangeSlider;

use super::ShowcaseSection;

const CODE_DATE_PICKER: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::date_picker::{DatePicker, DateValue};

#[component]
fn TargetDate() -> Element {
    let mut date = use_signal(|| Some(DateValue { year: 2026, month: 12, day: 12 }));
    rsx! {
        DatePicker {
            value: date(),
            on_change: move |next| date.set(next),
        }
    }
}"#;

const CODE_OTP_INPUT: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::otp_input::OtpInput;

#[component]
fn PairingCode() -> Element {
    let mut code = use_signal(String::new);
    rsx! {
        OtpInput {
            aria_label: "Pairing code".into(),
            value: code(),
            length: 6,
            on_change: move |next| code.set(next),
        }
    }
}"#;

const CODE_RANGE_SLIDER: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::slider::RangeSlider;

#[component]
fn LatencyRange() -> Element {
    let mut lo = use_signal(|| 20.0_f64);
    let mut hi = use_signal(|| 76.0_f64);
    rsx! {
        RangeSlider {
            start: lo(),
            end: hi(),
            min: 0.0,
            max: 100.0,
            show_value: true,
            unit: "%".into(),
            on_start_change: move |v| lo.set(v),
            on_end_change: move |v| hi.set(v),
        }
    }
}"#;

const CODE_MENU_ITEMS: &str = r#"use dioxus::prelude::*;
use vmux_ui::components::menu_items::{MenuCheckboxItem, MenuRadioItem, MenuSubmenu};

#[component]
fn ViewMenuItems() -> Element {
    let mut wrap = use_signal(|| true);
    let mut theme = use_signal(|| "dark");
    rsx! {
        MenuCheckboxItem { label: "Word wrap".into(), checked: wrap(), on_checked_change: move |v| wrap.set(v) }
        MenuRadioItem { label: "Dark".into(), checked: theme() == "dark", on_select: move |_| theme.set("dark") }
        MenuSubmenu {
            label: "Export".into(),
            MenuCheckboxItem { label: "Embed fonts".into(), checked: false, on_checked_change: move |_| {} }
        }
    }
}"#;

#[component]
pub(super) fn ExtendedParitySections() -> Element {
    let mut picked_date = use_signal(|| {
        Some(DateValue {
            year: 2026,
            month: 12,
            day: 12,
        })
    });
    let mut otp_code = use_signal(|| "4829".to_string());
    let mut range_start = use_signal(|| 20.0_f64);
    let mut range_end = use_signal(|| 76.0_f64);
    let mut word_wrap = use_signal(|| true);
    let mut minimap = use_signal(|| false);
    let mut menu_theme = use_signal(|| "dark");
    let mut ansi_colors = use_signal(|| true);
    let mut embed_fonts = use_signal(|| false);

    rsx! {
        ShowcaseSection {
            slug: "date-picker",
            category: "Controls",
            title: "DatePicker",
            description: "Calendar popover backed by `vmux_ecs::DatePickerPlugin` with month navigation, min/max bounds, and `use_presence` motion.",
            code: CODE_DATE_PICKER,
            preview: rsx! {
                div { class: "flex min-h-36 flex-wrap items-center justify-between gap-4 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    DatePicker {
                        value: picked_date(),
                        min_date: Some(DateValue {
                            year: 2026,
                            month: 12,
                            day: 1,
                        }),
                        max_date: Some(DateValue {
                            year: 2027,
                            month: 3,
                            day: 31,
                        }),
                        on_change: move |next| picked_date.set(next),
                    }
                    span { class: "font-mono text-xs text-text-faint",
                        "selected: {picked_date().map(|d| d.to_string()).unwrap_or_else(|| \"none\".to_string())}"
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "otp-input",
            category: "Controls",
            title: "OtpInput",
            description: "Segmented PIN and device pairing code input with `autocomplete=\"one-time-code\"`, numeric filtering, and paste distribution.",
            code: CODE_OTP_INPUT,
            preview: rsx! {
                div { class: "flex flex-wrap items-center justify-between gap-4 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    OtpInput {
                        aria_label: "Pairing code".to_string(),
                        value: otp_code(),
                        length: 6,
                        on_change: move |next| otp_code.set(next),
                    }
                    span { class: "font-mono text-xs text-text-faint", "code: \"{otp_code()}\"" }
                }
            },
        }

        ShowcaseSection {
            slug: "range-slider",
            category: "Controls",
            title: "RangeSlider",
            description: "Two-handle bounded range slider backed by `vmux_ecs::SliderPlugin` enforcing `start <= end` ordering.",
            code: CODE_RANGE_SLIDER,
            preview: rsx! {
                div { class: "rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    div { class: "max-w-md",
                        RangeSlider {
                            start: range_start(),
                            end: range_end(),
                            min: 0.0,
                            max: 100.0,
                            step: 2.0,
                            show_value: true,
                            unit: "%".to_string(),
                            on_start_change: move |v| range_start.set(v),
                            on_end_change: move |v| range_end.set(v),
                        }
                    }
                }
            },
        }

        ShowcaseSection {
            slug: "menu-items",
            category: "Controls",
            title: "MenuSubmenu, Checkbox & Radio Items",
            description: "Hierarchical nested submenus (`ArrowRight`/`ArrowLeft`) plus `menuitemcheckbox` and `menuitemradio` items backed by `vmux_ecs::MenuStatePlugin`.",
            code: CODE_MENU_ITEMS,
            preview: rsx! {
                div { class: "flex min-h-44 flex-wrap items-start justify-between gap-4 rounded-2xl border border-border bg-surface/60 px-6 py-8",
                    div { role: "menu", class: "w-56 rounded-xl border border-border bg-popover p-1 shadow-[var(--shadow-popover)]",
                        MenuCheckboxItem {
                            label: "Word wrap".to_string(),
                            checked: word_wrap(),
                            shortcut: Some("⌥Z".to_string()),
                            on_checked_change: move |v| word_wrap.set(v),
                        }
                        MenuCheckboxItem {
                            label: "Minimap".to_string(),
                            checked: minimap(),
                            on_checked_change: move |v| minimap.set(v),
                        }
                        MenuSeparator {}
                        MenuRadioItem {
                            label: "Light".to_string(),
                            checked: menu_theme() == "light",
                            on_select: move |()| menu_theme.set("light"),
                        }
                        MenuRadioItem {
                            label: "Dark".to_string(),
                            checked: menu_theme() == "dark",
                            on_select: move |()| menu_theme.set("dark"),
                        }
                        MenuSeparator {}
                        MenuSubmenu { label: "Export view".to_string(),
                            MenuCheckboxItem {
                                label: "Include ANSI colors".to_string(),
                                checked: ansi_colors(),
                                on_checked_change: move |v| ansi_colors.set(v),
                            }
                            MenuCheckboxItem {
                                label: "Embed font metadata".to_string(),
                                checked: embed_fonts(),
                                on_checked_change: move |v| embed_fonts.set(v),
                            }
                        }
                    }
                    span { class: "font-mono text-xs text-text-faint", "wrap={word_wrap()} · theme={menu_theme()} · ansi={ansi_colors()}" }
                }
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{AttributeValue, Event, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};

    #[test]
    fn extended_parity_sections_toggle_menu_checkbox_and_radio_items() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(|| {
            rsx! {
                dioxus_primitives::toast::ToastProvider {
                    ExtendedParitySections {}
                }
            }
        });
        let initial = dom.rebuild_to_vec();
        let html0 = dioxus_ssr::render(&dom);
        assert!(html0.contains("wrap=true · theme=dark · ansi=true"));
        assert!(html0.contains("selected: 2026-12-12"));

        let checked_ids: Vec<_> = initial
            .edits
            .iter()
            .filter_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "data-state",
                    value: AttributeValue::Text(v),
                    id,
                    ..
                } if v == "checked" => Some(*id),
                _ => None,
            })
            .collect();
        let unchecked_ids: Vec<_> = initial
            .edits
            .iter()
            .filter_map(|edit| match edit {
                Mutation::SetAttribute {
                    name: "data-state",
                    value: AttributeValue::Text(v),
                    id,
                    ..
                } if v == "unchecked" => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(checked_ids.len(), 2, "expected Word wrap + Dark checked");
        assert_eq!(unchecked_ids.len(), 2, "expected Minimap + Light unchecked");
        let click_all = |dom: &mut VirtualDom, id| {
            dom.runtime().handle_event(
                "click",
                Event::new(
                    EventData::Mouse(SerializedMouseData::default()).into_any(),
                    true,
                ),
                id,
            );
            dom.render_immediate_to_vec();
        };
        click_all(&mut dom, checked_ids[1]);
        click_all(&mut dom, unchecked_ids[0]);

        let html1 = dioxus_ssr::render(&dom);
        assert!(
            html1.contains("wrap=false · theme=light · ansi=true"),
            "clicking Word wrap checkbox and Light radio must update live state: {html1}"
        );
    }
}
