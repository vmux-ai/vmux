#![allow(non_snake_case)]

use crate::event::{SettingsEditRequest, SettingsRequest};
use crate::state::SettingsSelectOption;
use dioxus::prelude::*;
use vmux_ui::components::input::{Input, InputGroup, InputSize};
use vmux_ui::components::select::{SelectField, SelectOptionItem, SelectSize};
use vmux_ui::components::switch::{Switch, SwitchSize};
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
    rsx! {
        div { class: "grid grid-cols-2 gap-2 sm:grid-cols-3",
            for option in options {
                ThemePresetSwatch {
                    key: "{option.value}",
                    path: path.clone(),
                    preset_id: option.value.clone(),
                    label: option.label,
                    selected: option.value == value,
                }
            }
        }
    }
}

#[component]
fn ThemePresetSwatch(path: String, preset_id: String, label: String, selected: bool) -> Element {
    let swatch = vmux_ui::theme::ThemePreset::from_id(&preset_id)
        .unwrap_or_default()
        .swatch();
    let [lb_r, lb_g, lb_b] = swatch.light_bg;
    let [db_r, db_g, db_b] = swatch.dark_bg;
    let [ac_r, ac_g, ac_b] = swatch.accent;
    let class = if selected {
        "flex cursor-pointer items-center gap-2.5 rounded-lg border border-primary bg-accent/70 px-2.5 py-2 text-left text-xs font-medium text-foreground transition-colors"
    } else {
        "flex cursor-pointer items-center gap-2.5 rounded-lg border border-border bg-card/50 px-2.5 py-2 text-left text-xs font-medium text-muted-foreground transition-colors hover:bg-accent/50 hover:text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            aria_pressed: if selected { "true" } else { "false" },
            class: "{class}",
            onclick: move |_| {
                let _ = send(&SettingsRequest {
                    path: path.clone(),
                    value: serde_json::json!(preset_id).into(),
                });
            },
            span { class: "flex shrink-0 items-center -space-x-1",
                span {
                    class: "h-3.5 w-3.5 rounded-full border border-foreground/15",
                    style: "background: rgb({lb_r}, {lb_g}, {lb_b});",
                }
                span {
                    class: "h-3.5 w-3.5 rounded-full border border-foreground/15",
                    style: "background: rgb({db_r}, {db_g}, {db_b});",
                }
                span {
                    class: "h-3.5 w-3.5 rounded-full border border-foreground/15",
                    style: "background: rgb({ac_r}, {ac_g}, {ac_b});",
                }
            }
            span { class: "truncate", "{label}" }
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
                    if matches!(key, Key::Control | Key::Shift | Key::Alt | Key::Meta) {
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
