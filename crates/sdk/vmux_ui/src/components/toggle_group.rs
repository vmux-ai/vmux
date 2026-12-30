use crate::cn::cn;
use crate::icon::{LineIcon, LineIconView};
use crate::transport::{HostBinding, HostEffect};
use dioxus::core::current_scope_id;
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToggleOption {
    pub value: String,
    pub label: String,
    pub icon: Option<LineIcon>,
    pub disabled: bool,
}

impl ToggleOption {
    pub fn new(value: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            icon: None,
            disabled: false,
        }
    }

    pub fn with_icon(mut self, icon: LineIcon) -> Self {
        self.icon = Some(icon);
        self
    }
}

#[component]
pub fn Toggle(
    pressed: bool,
    on_pressed_change: EventHandler<bool>,
    #[props(default)] disabled: bool,
    #[props(default)] aria_label: String,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let state_class = if pressed {
        "bg-surface-active text-foreground ring-1 ring-inset ring-border"
    } else {
        "text-muted-foreground hover:bg-surface-hover hover:text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            disabled,
            aria_pressed: pressed,
            aria_label: (!aria_label.is_empty()).then_some(aria_label),
            "data-slot": "toggle",
            "data-state": if pressed { "on" } else { "off" },
            class: cn([
                "inline-flex h-8 cursor-pointer select-none items-center justify-center gap-1.5 rounded-md px-2.5 text-ui-xs font-medium transition-[background-color,color,transform] duration-150 active:scale-[0.97] focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-45 motion-reduce:transition-none",
                state_class,
                class.as_str(),
            ]),
            onclick: move |_| {
                if !disabled {
                    on_pressed_change.call(!pressed);
                }
            },
            {children}
        }
    }
}

#[component]
pub fn ToggleGroup(
    items: Vec<ToggleOption>,
    pressed_values: Vec<String>,
    on_change: EventHandler<Vec<String>>,
    #[props(default)] multiple: bool,
    #[props(default)] aria_label: String,
    #[props(default)] class: String,
) -> Element {
    let enabled_values: Vec<String> = items
        .iter()
        .filter(|item| !item.disabled)
        .map(|item| item.value.clone())
        .collect();

    let scope_id = use_hook(|| current_scope_id().0);
    let active_tab_stop = enabled_values
        .iter()
        .find(|val| pressed_values.iter().any(|p| p == *val))
        .or_else(|| enabled_values.first())
        .cloned();

    rsx! {
        div {
            role: "group",
            aria_label: (!aria_label.is_empty()).then_some(aria_label),
            "data-slot": "toggle-group",
            class: cn([
                "inline-flex items-center gap-0.5 rounded-lg border border-border bg-card p-0.5",
                class.as_str(),
            ]),
            for item in items {
                {
                    let is_pressed = pressed_values.iter().any(|v| v == &item.value);
                    let disabled = item.disabled;
                    let is_tab_stop = !disabled
                        && active_tab_stop.as_deref() == Some(item.value.as_str());
                    let button_id = format!("vmux-toggle-{scope_id}-{}", item.value);
                    let val = item.value.clone();
                    let key_val = item.value.clone();
                    let current = pressed_values.clone();
                    let nav_vals = enabled_values.clone();
                    let btn_class = if is_pressed {
                        "inline-flex h-7 cursor-pointer select-none items-center gap-1.5 rounded-md bg-popover px-2.5 text-ui-xs font-medium text-foreground shadow-xs ring-1 ring-inset ring-border transition-colors duration-150 focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-45 dark:bg-surface-active"
                    } else {
                        "inline-flex h-7 cursor-pointer select-none items-center gap-1.5 rounded-md px-2.5 text-ui-xs font-medium text-muted-foreground transition-colors duration-150 hover:bg-surface-subtle hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-45"
                    };
                    rsx! {
                        button {
                            key: "tg-{item.value}",
                            id: "{button_id}",
                            r#type: "button",
                            tabindex: if is_tab_stop { "0" } else { "-1" },
                            disabled,
                            aria_pressed: is_pressed,
                            "data-state": if is_pressed { "on" } else { "off" },
                            class: btn_class,
                            onclick: move |_| {
                                if disabled {
                                    return;
                                }
                                let mut next = current.clone();
                                if multiple {
                                    if let Some(pos) = next.iter().position(|v| v == &val) {
                                        next.remove(pos);
                                    } else {
                                        next.push(val.clone());
                                    }
                                } else if is_pressed {
                                    next.clear();
                                } else {
                                    next = vec![val.clone()];
                                }
                                on_change.call(next);
                            },
                            onkeydown: move |event: KeyboardEvent| {
                                if disabled || nav_vals.is_empty() {
                                    return;
                                }
                                let Some(pos) = nav_vals.iter().position(|v| v == &key_val) else {
                                    return;
                                };
                                let next_idx = match event.key() {
                                    Key::ArrowRight => Some((pos + 1) % nav_vals.len()),
                                    Key::ArrowLeft => Some(if pos == 0 {
                                        nav_vals.len() - 1
                                    } else {
                                        pos - 1
                                    }),
                                    Key::Home => Some(0),
                                    Key::End => Some(nav_vals.len() - 1),
                                    _ => None,
                                };
                                if let Some(target_idx) = next_idx {
                                    event.prevent_default();
                                    let chosen = nav_vals[target_idx].clone();
                                    let target_id = format!("vmux-toggle-{scope_id}-{chosen}");
                                    if !multiple {
                                        on_change.call(vec![chosen]);
                                    }
                                    HostBinding::emit_effect(HostEffect::Focus {
                                        element: target_id,
                                    });
                                }
                            },
                            if let Some(icon) = item.icon {
                                LineIconView { icon, class: "size-3.5 shrink-0".to_string() }
                            }
                            "{item.label}"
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
    fn ToggleGroupDemo() -> Element {
        rsx! {
            ToggleGroup {
                aria_label: "Formatting".to_string(),
                multiple: true,
                pressed_values: vec!["bold".into()],
                on_change: move |_| {},
                items: vec![
                    ToggleOption::new("bold", "Bold"),
                    ToggleOption::new("italic", "Italic"),
                ],
            }
        }
    }

    #[test]
    fn toggle_group_renders_aria_pressed_states() {
        let mut dom = VirtualDom::new(ToggleGroupDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"group\""), "{html}");
        assert!(html.contains("aria-pressed=true"), "{html}");
        assert!(html.contains("aria-pressed=false"), "{html}");
    }
}
