use crate::{
    GalleryCheckedRequest, GalleryChoiceRequest, GalleryClickRequest, GalleryDialogRequest,
    GalleryProgressRequest, GalleryTextRequest, GalleryUiState, Story,
};
use dioxus::prelude::*;
use vmux_ui::components::accordion::{Accordion, AccordionSection};
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::combobox::{Combobox, ComboboxItem};
use vmux_ui::components::date_picker::{DatePicker, DateValue};
use vmux_ui::components::drawer::{Drawer, DrawerSide};
use vmux_ui::components::hover_card::{HoverCard, HoverCardPlacement};
use vmux_ui::components::menu_items::{MenuCheckboxItem, MenuRadioItem, MenuSubmenu};
use vmux_ui::components::meter::{Meter, Spinner, SpinnerSize};
use vmux_ui::components::number_field::NumberField;
use vmux_ui::components::otp_input::OtpInput;
use vmux_ui::components::popover::{Popover, PopoverPlacement};
use vmux_ui::components::radio::{RadioGroup, RadioOption};
use vmux_ui::components::scroll_area::ScrollArea;
use vmux_ui::components::separator::{Separator, SeparatorOrientation};
use vmux_ui::components::slider::{RangeSlider, Slider};
use vmux_ui::components::tag::{Tag, TagTone};
use vmux_ui::components::toggle_group::{Toggle, ToggleGroup, ToggleOption};
use vmux_ui::hooks::send;

#[component]
pub(crate) fn ParityPreview(state: GalleryUiState) -> Element {
    let revision = state.revision;
    let progress = state.progress;
    let choice_value = match state.choice.as_str() {
        "one" | "two" | "three" => state.choice.as_str(),
        _ => "two",
    };
    let range_end = state
        .text
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
        .map_or(90.0, |v| v.clamp(0.0, 100.0));
    let sub_checked = state.text != "off";
    let accordion_expanded: Vec<String> = if state.text.trim() == "-" {
        Vec::new()
    } else if state.text.trim().is_empty() {
        if state.checked {
            vec!["a".to_string()]
        } else {
            Vec::new()
        }
    } else {
        state
            .text
            .split(',')
            .map(str::trim)
            .filter(|s| matches!(*s, "a" | "b"))
            .map(str::to_string)
            .collect()
    };
    let combobox_selected: Vec<String> = if state.text.trim() == "-" {
        Vec::new()
    } else if state.text.trim().is_empty() {
        vec!["rust".to_string()]
    } else {
        state
            .text
            .split(',')
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .collect()
    };
    let parsed_date = {
        let mut parts = state.text.trim().split('-');
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(y), Some(m), Some(d), None) => y
                .parse::<i32>()
                .ok()
                .zip(m.parse::<u8>().ok())
                .zip(d.parse::<u8>().ok())
                .map(|((year, month), day)| DateValue { year, month, day }),
            _ => None,
        }
        .or(Some(DateValue {
            year: 2026,
            month: 12,
            day: 12,
        }))
    };

    rsx! {
        fieldset { disabled: state.disabled, class: "space-y-6",
            match state.story {
                Story::Accordion => {
                    let current_expanded = accordion_expanded.clone();
                    rsx! {
                        Accordion {
                            id_prefix: "gallery-acc".to_string(),
                            expanded_ids: accordion_expanded,
                            on_toggle: move |id: String| {
                                let mut next = current_expanded.clone();
                                if let Some(pos) = next.iter().position(|item| item == &id) {
                                    next.remove(pos);
                                } else {
                                    next.push(id);
                                }
                                let _ = send(&GalleryTextRequest {
                                    revision,
                                    text: if next.is_empty() {
                                        "-".to_string()
                                    } else {
                                        next.join(",")
                                    },
                                });
                            },
                            items: vec![
                                AccordionSection {
                                    id: "a".to_string(),
                                    title: "Shared ECS state".to_string(),
                                    subtitle: Some("Pure-data Bevy plugin".to_string()),
                                    disabled: false,
                                    content: rsx! { "Canonical state across Desktop, TUI, and Web." },
                                },
                                AccordionSection {
                                    id: "b".to_string(),
                                    title: "OKLCH tokens".to_string(),
                                    subtitle: None,
                                    disabled: false,
                                    content: rsx! { "12-step neutral ramp verified for WCAG AA." },
                                },
                            ],
                        }
                    }
                },
                Story::Combobox => rsx! {
                    div { class: "max-w-sm",
                        Combobox {
                            multiple: true,
                            disabled: state.disabled,
                            selected: combobox_selected,
                            items: vec![
                                ComboboxItem {
                                    value: "rust".into(),
                                    label: "Rust".into(),
                                    secondary: Some("Systems".into()),
                                    ..ComboboxItem::default()
                                },
                                ComboboxItem {
                                    value: "bevy".into(),
                                    label: "Bevy ECS".into(),
                                    secondary: Some("State".into()),
                                    ..ComboboxItem::default()
                                },
                                ComboboxItem {
                                    value: "dioxus".into(),
                                    label: "Dioxus".into(),
                                    secondary: Some("UI".into()),
                                    ..ComboboxItem::default()
                                },
                            ],
                            on_change: move |next: Vec<String>| {
                                let text = if next.is_empty() {
                                    "-".to_string()
                                } else {
                                    next.join(",")
                                };
                                let _ = send(&GalleryTextRequest { revision, text });
                            },
                        }
                    }
                },
                Story::DatePicker => rsx! {
                    DatePicker {
                        disabled: state.disabled,
                        value: parsed_date,
                        on_change: move |date: Option<DateValue>| {
                            let text = date.map(|value| value.to_string()).unwrap_or_default();
                            let _ = send(&GalleryTextRequest { revision, text });
                        },
                    }
                },
                Story::Drawer => rsx! {
                    Button {
                        variant: ButtonVariant::Primary,
                        onclick: move |_: MouseEvent| {
                            let _ = send(&GalleryDialogRequest { revision, open: true });
                        },
                        "Open Drawer"
                    }
                    Drawer {
                        open: state.dialog_open,
                        side: DrawerSide::Right,
                        title: "Inspector Drawer".to_string(),
                        description: "Slide-in overlay with FocusTrap.".to_string(),
                        on_open_change: move |open: bool| {
                            let _ = send(&GalleryDialogRequest { revision, open });
                        },
                        "Drawer body"
                    }
                },
                Story::HoverCard => rsx! {
                    HoverCard {
                        placement: HoverCardPlacement::Bottom,
                        trigger: rsx! { Button { variant: ButtonVariant::Outline, size: ButtonSize::Sm, "Hover me" } },
                        "Delayed rich hover preview."
                    }
                },
                Story::MenuItems => rsx! {
                    div { role: "menu", class: "w-56 rounded-xl border border-border bg-popover p-1 shadow-[var(--shadow-popover)]",
                        MenuCheckboxItem {
                            label: "Word wrap".to_string(),
                            checked: state.checked,
                            disabled: state.disabled,
                            on_checked_change: move |checked: bool| {
                                let _ = send(&GalleryCheckedRequest { revision, checked });
                            },
                        }
                        MenuRadioItem {
                            label: "Dark theme".to_string(),
                            checked: state.checked,
                            disabled: state.disabled,
                            on_select: move |(): ()| {
                                let _ = send(&GalleryClickRequest { revision, label: "MenuRadioItem".to_string() });
                            },
                        }
                        MenuSubmenu { label: "More options".to_string(), disabled: state.disabled,
                            MenuCheckboxItem {
                                label: "Minimap".to_string(),
                                checked: sub_checked,
                                disabled: state.disabled,
                                on_checked_change: move |checked: bool| {
                                    let _ = send(&GalleryTextRequest {
                                        revision,
                                        text: if checked { "on".into() } else { "off".into() },
                                    });
                                },
                            }
                        }
                    }
                },
                Story::Meter => rsx! {
                    div { class: "max-w-sm space-y-4",
                        Meter {
                            value: progress,
                            label: "Quota".to_string(),
                            value_text: format!("{:.0}%", progress),
                            warning_threshold: Some(75.0),
                            danger_threshold: Some(90.0),
                        }
                        div { class: "flex items-center gap-3",
                            Spinner { size: SpinnerSize::Xs }
                            Spinner { size: SpinnerSize::Sm }
                            Spinner { size: SpinnerSize::Md }
                            Spinner { size: SpinnerSize::Lg }
                        }
                    }
                },
                Story::NumberField => rsx! {
                    NumberField {
                        aria_label: "Font size".to_string(),
                        value: progress,
                        min: 0.0,
                        max: 100.0,
                        step: 1.0,
                        unit: "px".to_string(),
                        disabled: state.disabled,
                        on_change: move |value: f64| {
                            let _ = send(&GalleryProgressRequest { revision, value });
                        },
                    }
                },
                Story::OtpInput => rsx! {
                    OtpInput {
                        aria_label: "Pairing code".to_string(),
                        value: state.text.clone(),
                        length: 6,
                        disabled: state.disabled,
                        on_change: move |text: String| {
                            let _ = send(&GalleryTextRequest { revision, text });
                        },
                    }
                },
                Story::Popover => rsx! {
                    Popover {
                        open: state.dialog_open,
                        placement: PopoverPlacement::Bottom,
                        on_open_change: move |open: bool| {
                            let _ = send(&GalleryDialogRequest { revision, open });
                        },
                        trigger: rsx! { Button { variant: ButtonVariant::Outline, "Toggle Popover" } },
                        "Anchored popover content."
                    }
                },
                Story::RadioGroup => rsx! {
                    RadioGroup {
                        aria_label: "Density".to_string(),
                        value: choice_value.to_string(),
                        options: vec![
                            RadioOption {
                                value: "one".into(),
                                label: "Compact".into(),
                                ..RadioOption::default()
                            },
                            RadioOption {
                                value: "two".into(),
                                label: "Comfortable".into(),
                                ..RadioOption::default()
                            },
                            RadioOption {
                                value: "three".into(),
                                label: "Spacious".into(),
                                ..RadioOption::default()
                            },
                        ],
                        on_change: move |choice: String| {
                            let _ = send(&GalleryChoiceRequest { revision, choice });
                        },
                    }
                },
                Story::ScrollArea => rsx! {
                    ScrollArea { class: "h-32 max-w-sm rounded-xl border border-border bg-card p-3".to_string(),
                        div { class: "py-1 text-xs text-muted-foreground", "Scrollable row 1" }
                        div { class: "py-1 text-xs text-muted-foreground", "Scrollable row 2" }
                        div { class: "py-1 text-xs text-muted-foreground", "Scrollable row 3" }
                        div { class: "py-1 text-xs text-muted-foreground", "Scrollable row 4" }
                        div { class: "py-1 text-xs text-muted-foreground", "Scrollable row 5" }
                    }
                },
                Story::Separator => rsx! {
                    div { class: "max-w-sm space-y-3",
                        Separator {}
                        Separator { label: Some("or".to_string()), decorative: false }
                        div { class: "flex h-5 items-center gap-3 text-xs",
                            span { "Desktop" }
                            Separator { orientation: SeparatorOrientation::Vertical, decorative: false }
                            span { "TUI" }
                        }
                    }
                },
                Story::Slider => rsx! {
                    div { class: "max-w-sm space-y-4",
                        Slider {
                            aria_label: "Level".to_string(),
                            value: progress,
                            disabled: state.disabled,
                            show_value: true,
                            unit: "%".to_string(),
                            on_change: move |value: f64| {
                                let _ = send(&GalleryProgressRequest { revision, value });
                            },
                        }
                        RangeSlider {
                            start: progress.min(range_end),
                            end: range_end,
                            disabled: state.disabled,
                            show_value: true,
                            unit: "%".to_string(),
                            on_start_change: move |value: f64| {
                                let _ = send(&GalleryProgressRequest { revision, value });
                            },
                            on_end_change: move |value: f64| {
                                let _ = send(&GalleryTextRequest {
                                    revision,
                                    text: format!("{value:.0}"),
                                });
                            },
                        }
                    }
                },
                Story::Tag => rsx! {
                    div { class: "flex flex-wrap gap-2",
                        Tag { label: "Primary".to_string(), tone: TagTone::Primary }
                        Tag { label: "Success".to_string(), tone: TagTone::Success }
                        Tag {
                            label: "Info".to_string(),
                            tone: TagTone::Info,
                            on_remove: move |(): ()| {
                                let _ = send(&GalleryClickRequest { revision, label: "Tag.remove".to_string() });
                            },
                        }
                        Tag { label: "Warning".to_string(), tone: TagTone::Warning }
                        Tag { label: "Destructive".to_string(), tone: TagTone::Destructive }
                    }
                },
                Story::ToggleGroup => rsx! {
                    div { class: "flex flex-wrap items-center gap-3",
                        Toggle {
                            pressed: state.checked,
                            disabled: state.disabled,
                            on_pressed_change: move |checked: bool| {
                                let _ = send(&GalleryCheckedRequest { revision, checked });
                            },
                            "Wrap"
                        }
                        ToggleGroup {
                            aria_label: "Format".to_string(),
                            pressed_values: vec![choice_value.to_string()],
                            items: vec![
                                ToggleOption {
                                    value: "one".into(),
                                    label: "Left".into(),
                                    ..ToggleOption::default()
                                },
                                ToggleOption {
                                    value: "two".into(),
                                    label: "Center".into(),
                                    ..ToggleOption::default()
                                },
                                ToggleOption {
                                    value: "three".into(),
                                    label: "Right".into(),
                                    ..ToggleOption::default()
                                },
                            ],
                            on_change: move |vals: Vec<String>| {
                                if let Some(choice) = vals.first().cloned() {
                                    let _ = send(&GalleryChoiceRequest { revision, choice });
                                }
                            },
                        }
                    }
                },
                _ => rsx! {},
            }
        }
    }
}
