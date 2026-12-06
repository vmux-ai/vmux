#![allow(non_snake_case)]

use crate::event::{SettingsEditRequest, SettingsRequest};
use crate::state::SettingsSelectOption;
use dioxus::prelude::*;
use vmux_ui::components::input::Input;
use vmux_ui::components::manager::{ManagerSelect, ManagerSelectItem};
use vmux_ui::components::switch::{Switch, SwitchThumb};
use vmux_ui::focus::FocusClaim;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::primitives::Attributes;

#[component]
pub(super) fn Toggle(path: String, value: bool) -> Element {
    rsx! {
        div { class: "origin-right scale-90",
            Switch {
                checked: value,
                on_checked_change: move |checked| {
                    let _ = send(&SettingsRequest {
                        path: path.clone(),
                        value: serde_json::json!(checked).into(),
                    });
                },
                SwitchThumb { attributes: vec![] }
            }
        }
    }
}

#[component]
pub(super) fn IntInput(path: String, value: String) -> Element {
    rsx! {
        Input {
            attributes: Attributes::new()
                .attr("type", "number")
                .attr("step", "1")
                .attr("value", value)
                .class("h-7 w-20 bg-transparent px-2 py-1 text-right text-xs tabular-nums dark:bg-transparent")
                .into_vec(),
            oninput: move |event: FormEvent| {
                let _ = send(&SettingsEditRequest {
                    path: path.clone(),
                    draft: event.value(),
                });
            },
            placeholder: None::<String>,
            children: rsx! {},
        }
    }
}

#[component]
pub(super) fn NumberInput(path: String, value: String, step: f64) -> Element {
    rsx! {
        Input {
            attributes: Attributes::new()
                .attr("type", "number")
                .attr("step", step.to_string())
                .attr("value", value)
                .class("h-7 w-20 bg-transparent px-2 py-1 text-right text-xs tabular-nums dark:bg-transparent")
                .into_vec(),
            oninput: move |event: FormEvent| {
                let _ = send(&SettingsEditRequest {
                    path: path.clone(),
                    draft: event.value(),
                });
            },
            placeholder: None::<String>,
            children: rsx! {},
        }
    }
}

#[component]
pub(super) fn TextInput(path: String, value: String, placeholder: Option<String>) -> Element {
    let placeholder = placeholder.unwrap_or_default();
    rsx! {
        Input {
            attributes: Attributes::new()
                .attr("type", "text")
                .attr("value", value)
                .attr("placeholder", placeholder)
                .class("h-7 w-full bg-transparent px-2 py-1 text-xs dark:bg-transparent")
                .into_vec(),
            oninput: move |event: FormEvent| {
                let _ = send(&SettingsEditRequest {
                    path: path.clone(),
                    draft: event.value(),
                });
            },
            placeholder: None::<String>,
            children: rsx! {},
        }
    }
}

#[component]
pub(super) fn SelectInput(
    path: String,
    value: String,
    options: Vec<SettingsSelectOption>,
) -> Element {
    let items = options
        .into_iter()
        .map(|option| ManagerSelectItem {
            value: option.value,
            label: option.label,
        })
        .collect();
    rsx! {
        ManagerSelect {
            items,
            value: (!value.is_empty()).then_some(value),
            placeholder: String::new(),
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
pub(super) fn ChordEditor(path: String, text: String) -> Element {
    let key_capture_id = "vmux-settings-key-capture";
    let mut recording = use_signal(|| false);
    let mut feedback = use_signal(|| None::<String>);

    use_effect(move || {
        if recording() {
            FocusClaim::new(key_capture_id).request();
        }
    });

    if recording() {
        let preview = feedback().unwrap_or_else(|| translate("settings-press-key"));
        rsx! {
            button {
                r#type: "button",
                id: key_capture_id,
                tabindex: "0",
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
                    let key = match key {
                        Key::Character(key) => key,
                        key => key.to_string(),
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
                class: "inline-flex cursor-pointer items-center rounded-md bg-foreground/[0.055] px-2 py-1 font-mono text-[11px] text-foreground transition-colors hover:bg-foreground/[0.09]",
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
