use crate::cn::cn;
use crate::transport::{HostBinding, HostEffect};
use dioxus::core::current_scope_id;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RadioGroupOrientation {
    #[default]
    Vertical,
    Horizontal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RadioOption {
    pub value: String,
    pub label: String,
    pub description: Option<String>,
    pub disabled: bool,
}

impl RadioOption {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            description: None,
            disabled: false,
        }
    }
}

#[component]
pub fn RadioGroup(
    options: Vec<RadioOption>,
    value: String,
    on_change: EventHandler<String>,
    #[props(default)] orientation: RadioGroupOrientation,
    #[props(default)] aria_label: String,
    #[props(default)] class: String,
) -> Element {
    let layout = match orientation {
        RadioGroupOrientation::Vertical => "flex flex-col gap-2",
        RadioGroupOrientation::Horizontal => "flex flex-wrap items-center gap-3",
    };
    let orientation_attr = match orientation {
        RadioGroupOrientation::Vertical => "vertical",
        RadioGroupOrientation::Horizontal => "horizontal",
    };
    let enabled_values: Vec<String> = options
        .iter()
        .filter(|opt| !opt.disabled)
        .map(|opt| opt.value.clone())
        .collect();
    let scope_id = use_hook(|| current_scope_id().0);
    let has_checked_enabled = enabled_values.iter().any(|candidate| candidate == &value);
    let fallback_focus = enabled_values.first().cloned();

    rsx! {
        div {
            role: "radiogroup",
            aria_orientation: orientation_attr,
            aria_label: (!aria_label.is_empty()).then_some(aria_label),
            "data-slot": "radio-group",
            class: cn([layout, class.as_str()]),
            for option in options {
                {
                    let checked = option.value == value;
                    let disabled = option.disabled;
                    let is_tab_stop = !disabled
                        && (checked
                            || (!has_checked_enabled
                                && fallback_focus.as_deref() == Some(option.value.as_str())));
                    let radio_id = format!("vmux-radio-{scope_id}-{}", option.value);
                    let click_value = option.value.clone();
                    let key_value = option.value.clone();
                    let nav_values = enabled_values.clone();
                    let indicator_box = if checked {
                        "mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border border-primary bg-primary text-primary-foreground shadow-xs transition-[background-color,border-color,transform] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none"
                    } else {
                        "mt-0.5 flex size-4 shrink-0 items-center justify-center rounded-full border border-control-border bg-control-bg shadow-xs transition-[background-color,border-color,transform] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] group-hover/radio:border-control-border-hover motion-reduce:transition-none"
                    };
                    let dot_class = if checked {
                        "size-1.5 rounded-full bg-current scale-100 opacity-100 transition-[transform,opacity] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none"
                    } else {
                        "size-1.5 rounded-full bg-current scale-50 opacity-0 transition-[transform,opacity] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none"
                    };
                    rsx! {
                        button {
                            key: "radio-{option.value}",
                            id: "{radio_id}",
                            r#type: "button",
                            role: "radio",
                            tabindex: if is_tab_stop { "0" } else { "-1" },
                            disabled,
                            aria_checked: checked,
                            "data-slot": "radio-item",
                            "data-state": if checked { "checked" } else { "unchecked" },
                            class: "group/radio flex cursor-pointer items-start gap-2.5 rounded-lg px-2 py-1.5 text-start transition-colors duration-150 hover:bg-surface-subtle focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 focus-visible:ring-offset-1 focus-visible:ring-offset-background disabled:cursor-not-allowed disabled:opacity-45 motion-reduce:transition-none",
                            onclick: move |_| {
                                if !disabled {
                                    on_change.call(click_value.clone());
                                }
                            },
                            onkeydown: move |event: KeyboardEvent| {
                                if disabled || nav_values.is_empty() {
                                    return;
                                }
                                let Some(pos) = nav_values.iter().position(|item| item == &key_value) else {
                                    return;
                                };
                                let next_idx = match event.key() {
                                    Key::ArrowDown | Key::ArrowRight => {
                                        Some((pos + 1) % nav_values.len())
                                    }
                                    Key::ArrowUp | Key::ArrowLeft => Some(if pos == 0 {
                                        nav_values.len() - 1
                                    } else {
                                        pos - 1
                                    }),
                                    Key::Home => Some(0),
                                    Key::End => Some(nav_values.len() - 1),
                                    _ => None,
                                };
                                if let Some(target_idx) = next_idx {
                                    event.prevent_default();
                                    let target = nav_values[target_idx].clone();
                                    let target_id = format!("vmux-radio-{scope_id}-{target}");
                                    on_change.call(target);
                                    HostBinding::emit_effect(HostEffect::Focus {
                                        element: target_id,
                                    });
                                }
                            },
                            span { "aria-hidden": "true", class: indicator_box,
                                span { class: dot_class }
                            }
                            span { class: "min-w-0 flex-1",
                                span { class: "block text-ui font-medium text-foreground", "{option.label}" }
                                if let Some(description) = &option.description {
                                    span { class: "mt-0.5 block text-ui-xs leading-relaxed text-muted-foreground", "{description}" }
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
    use dioxus::core::VirtualDom;

    #[component]
    fn RadioDemo() -> Element {
        rsx! {
            RadioGroup {
                aria_label: "Density".to_string(),
                value: "compact".to_string(),
                on_change: move |_| {},
                options: vec![
                    RadioOption {
                        value: "compact".into(),
                        label: "Compact".into(),
                        description: Some("Tighter spacing".into()),
                        disabled: false,
                    },
                    RadioOption::new("comfortable", "Comfortable"),
                    RadioOption {
                        value: "spacious".into(),
                        label: "Spacious".into(),
                        description: None,
                        disabled: true,
                    },
                ],
            }
        }
    }

    #[test]
    fn radio_group_renders_roles_checked_state_and_roving_tabindex() {
        let mut dom = VirtualDom::new(RadioDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"radiogroup\""), "{html}");
        assert!(html.contains("role=\"radio\""), "{html}");
        assert!(html.contains("aria-checked=true"), "{html}");
        assert!(html.contains("aria-checked=false"), "{html}");
        assert!(html.contains("tabindex=\"0\""), "{html}");
        assert!(html.contains("tabindex=\"-1\""), "{html}");
    }
}
