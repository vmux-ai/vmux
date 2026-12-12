#![allow(non_snake_case)]

use crate::event::{SettingsEditRequest, SettingsRequest};
use crate::state::SettingsSelectOption;
use dioxus::prelude::*;
use vmux_ui::components::input::{Input, InputGroup, InputSize};
use vmux_ui::components::select::{SelectField, SelectOptionItem, SelectSize};
use vmux_ui::components::switch::{Switch, SwitchSize};
use vmux_ui::components::theme_picker::ThemePresetPicker as SharedThemePresetPicker;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

#[component]
pub(super) fn Toggle(
    id: String,
    aria_describedby: Option<String>,
    path: String,
    value: bool,
) -> Element {
    rsx! {
        Switch {
            id,
            aria_describedby,
            size: SwitchSize::Sm,
            checked: value,
            on_checked_change: move |checked| {
                let _ = send(&SettingsRequest {
                    path: path.clone(),
                    value: serde_json::json!(checked).into(),
                });
            },
        }
    }
}

#[component]
pub(super) fn IntInput(
    id: String,
    aria_describedby: Option<String>,
    path: String,
    value: String,
    min: Option<f64>,
    max: Option<f64>,
    unit: Option<String>,
    invalid: bool,
) -> Element {
    let min_attr = min.map(|v| (v as i64).to_string());
    let max_attr = max.map(|v| (v as i64).to_string());
    if let Some(unit) = unit {
        return rsx! {
            InputGroup {
                size: InputSize::Sm,
                invalid,
                class: "w-28 min-w-28".to_string(),
                trailing: rsx! { span { class: "pr-2 text-xs text-muted-foreground", "{unit}" } },
                Input {
                    id,
                    aria_describedby,
                    size: InputSize::Sm,
                    invalid,
                    r#type: "number",
                    step: "1",
                    min: min_attr,
                    max: max_attr,
                    value,
                    class: "text-right tabular-nums",
                    oninput: move |event: FormEvent| {
                        let _ = send(&SettingsEditRequest {
                            path: path.clone(),
                            draft: event.value(),
                        });
                    },
                }
            }
        };
    }
    rsx! {
        Input {
            id,
            aria_describedby,
            size: InputSize::Sm,
            invalid,
            r#type: "number",
            step: "1",
            min: min_attr,
            max: max_attr,
            value,
            class: "w-28 min-w-28 text-right tabular-nums",
            oninput: move |event: FormEvent| {
                let _ = send(&SettingsEditRequest {
                    path: path.clone(),
                    draft: event.value(),
                });
            },
        }
    }
}

#[component]
pub(super) fn NumberInput(
    id: String,
    aria_describedby: Option<String>,
    path: String,
    value: String,
    step: f64,
    min: Option<f64>,
    max: Option<f64>,
    unit: Option<String>,
    invalid: bool,
) -> Element {
    let min_attr = min.map(|v| v.to_string());
    let max_attr = max.map(|v| v.to_string());
    if let Some(unit) = unit {
        return rsx! {
            InputGroup {
                size: InputSize::Sm,
                invalid,
                class: "w-28 min-w-28".to_string(),
                trailing: rsx! { span { class: "pr-2 text-xs text-muted-foreground", "{unit}" } },
                Input {
                    id,
                    aria_describedby,
                    size: InputSize::Sm,
                    invalid,
                    r#type: "number",
                    step: step.to_string(),
                    min: min_attr,
                    max: max_attr,
                    value,
                    class: "text-right tabular-nums",
                    oninput: move |event: FormEvent| {
                        let _ = send(&SettingsEditRequest {
                            path: path.clone(),
                            draft: event.value(),
                        });
                    },
                }
            }
        };
    }
    rsx! {
        Input {
            id,
            aria_describedby,
            size: InputSize::Sm,
            invalid,
            r#type: "number",
            step: step.to_string(),
            min: min_attr,
            max: max_attr,
            value,
            class: "w-28 min-w-28 text-right tabular-nums",
            oninput: move |event: FormEvent| {
                let _ = send(&SettingsEditRequest {
                    path: path.clone(),
                    draft: event.value(),
                });
            },
        }
    }
}

#[component]
pub(super) fn TextInput(
    id: String,
    aria_describedby: Option<String>,
    path: String,
    value: String,
    placeholder: Option<String>,
    invalid: bool,
) -> Element {
    let placeholder = placeholder.unwrap_or_default();
    rsx! {
        Input {
            id,
            aria_describedby,
            size: InputSize::Sm,
            invalid,
            r#type: "text",
            value,
            placeholder,
            class: "w-full",
            oninput: move |event: FormEvent| {
                let _ = send(&SettingsEditRequest {
                    path: path.clone(),
                    draft: event.value(),
                });
            },
        }
    }
}

#[component]
pub(super) fn SelectInput(
    id: String,
    aria_describedby: Option<String>,
    path: String,
    value: String,
    options: Vec<SettingsSelectOption>,
    invalid: bool,
) -> Element {
    let items = options
        .into_iter()
        .map(|option| SelectOptionItem::new(option.value, option.label))
        .collect();
    rsx! {
        SelectField {
            id,
            aria_describedby,
            size: SelectSize::Sm,
            invalid,
            items,
            value: (!value.is_empty()).then_some(value),
            onselect: move |value| {
                let _ = send(&SettingsRequest {
                    path: path.clone(),
                    value: serde_json::json!(value).into(),
                });
            },
        }
    }
}

#[component]
pub(super) fn ThemePresetPicker(
    path: String,
    value: String,
    options: Vec<SettingsSelectOption>,
) -> Element {
    let items = options
        .into_iter()
        .map(|option| SelectOptionItem::new(option.value, option.label))
        .collect();
    rsx! {
        SharedThemePresetPicker {
            value,
            options: items,
            onselect: move |preset_id| {
                let _ = send(&SettingsRequest {
                    path: path.clone(),
                    value: serde_json::json!(preset_id).into(),
                });
            },
        }
    }
}

#[component]
pub(super) fn ChordEditor(id: String, path: String, text: String) -> Element {
    let key_capture_id = format!("{id}-capture");
    let mut recording = use_signal(|| false);
    let mut feedback = use_signal(|| None::<String>);

    if recording() {
        let preview = feedback().unwrap_or_else(|| translate("settings-press-key"));
        rsx! {
            button {
                r#type: "button",
                id: key_capture_id,
                tabindex: "0",
                onmounted: move |event| {
                    let element = event.data();
                    spawn(async move {
                        let _ = element.set_focus(true).await;
                    });
                },
                class: "inline-flex animate-pulse items-center gap-2 rounded-md border border-primary bg-primary/15 px-3 py-1 font-mono text-[11px] text-foreground outline-none",
                onkeydown: move |event: KeyboardEvent| {
                    event.prevent_default();
                    event.stop_propagation();
                    let key = event.key();
                    if key == Key::Escape {
                        recording.set(false);
                        feedback.set(None);
                        return;
                    }
                    if matches!(
                        key,
                        Key::Control
                            | Key::Shift
                            | Key::Alt
                            | Key::Meta
                            | Key::Super
                            | Key::AltGraph
                            | Key::CapsLock
                    ) {
                        return;
                    }
                    let code = format!("{:?}", event.code());
                    let key = if code == "Unidentified" {
                        match key {
                            Key::Character(key) => key,
                            key => key.to_string(),
                        }
                    } else {
                        code
                    };
                    let modifiers = event.modifiers();
                    let _ = send(&SettingsRequest {
                        path: path.clone(),
                        value: serde_json::json!({
                            "key": key,
                            "ctrl": modifiers.contains(Modifiers::CONTROL),
                            "shift": modifiers.contains(Modifiers::SHIFT),
                            "alt": modifiers.contains(Modifiers::ALT),
                            "super_key": modifiers.contains(Modifiers::META),
                        })
                        .into(),
                    });
                    feedback.set(Some(translate("settings-saved")));
                    recording.set(false);
                },
                onblur: move |_| {
                    recording.set(false);
                    feedback.set(None);
                },
                "{preview}"
            }
        }
    } else {
        rsx! {
            button {
                r#type: "button",
                id,
                class: "inline-flex cursor-pointer items-center rounded-md border border-control-border bg-control-bg px-2.5 py-1 font-mono text-[11px] text-foreground transition-colors hover:border-control-border-hover hover:bg-control-bg-hover focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/25",
                title: translate("settings-record-key"),
                onclick: move |_| {
                    feedback.set(None);
                    recording.set(true);
                },
                "{text}"
            }
        }
    }
}

#[component]
pub(super) fn Kbd(text: String) -> Element {
    rsx! {
        vmux_ui::components::kbd::Kbd {
            label: text,
            class: "border-0 bg-foreground/[0.055] px-2 py-1 text-[11px] font-normal".to_string(),
        }
    }
}
