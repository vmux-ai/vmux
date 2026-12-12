use dioxus::prelude::*;

use super::trigger::{DropdownToggleIndicator, DropdownTrigger};
use super::{Dropdown, DropdownAlign, DropdownOpenMode, DropdownPlacement, DropdownPopup};
use crate::cn::cn;

#[component]
pub fn DropdownOption(
    label: String,
    selected: bool,
    onclick: EventHandler<MouseEvent>,
    #[props(default)] disabled: bool,
    #[props(default)] title: String,
    #[props(default)] secondary: String,
    #[props(default)] class: String,
    #[props(default = rsx! {})] leading: Element,
    #[props(default = rsx! {})] trailing: Element,
) -> Element {
    let tone = if disabled {
        "cursor-not-allowed text-muted-foreground/45"
    } else if selected {
        "bg-foreground/[0.075] text-foreground"
    } else {
        "text-muted-foreground hover:bg-foreground/[0.055] hover:text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            disabled,
            "data-vmux-dropdown-option": "",
            aria_label: label.clone(),
            "data-vmux-dropdown-selected": if selected { "true" } else { "false" },
            class: cn([
                "flex min-h-8 w-full min-w-0 items-center gap-2 rounded-md px-2 py-1.5 text-left text-xs transition-colors duration-150 focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 data-[vmux-dropdown-active=true]:bg-foreground/[0.07] data-[vmux-dropdown-active=true]:text-foreground",
                tone,
                class.as_str(),
            ]),
            title,
            onclick: move |event| onclick.call(event),
            {leading}
            div { class: "min-w-0 flex-1",
                div { class: "truncate font-medium", "{label}" }
                if !secondary.is_empty() {
                    div { class: "truncate font-mono text-ui-xxs font-normal text-muted-foreground", "{secondary}" }
                }
            }
            {trailing}
        }
    }
}

#[component]
pub fn DropdownSelector(
    label: String,
    open: bool,
    on_open_change: EventHandler<bool>,
    on_dismiss: EventHandler<()>,
    #[props(default)] on_primary: Option<EventHandler<()>>,
    children: Element,
    #[props(default)] id: String,
    #[props(default)] aria_describedby: Option<String>,
    #[props(default)] title: String,
    #[props(default)] active: bool,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
    #[props(default)] trigger_class: String,
    #[props(default = true)] truncate: bool,
    #[props(default)] popup_class: String,
    #[props(default)] align: DropdownAlign,
    #[props(default)] placement: DropdownPlacement,
    #[props(default)] open_mode: DropdownOpenMode,
    #[props(default = 120)] hover_delay_ms: u32,
    #[props(default)] match_width: bool,
    #[props(default)] horizontal_inset: f64,
    #[props(default = 4.0)] gap: f64,
    #[props(default)] always_show_indicator: bool,
    #[props(default = rsx! {})] leading: Element,
    #[props(default = rsx! {})] trailing: Element,
) -> Element {
    rsx! {
        Dropdown {
            open,
            keyboard_navigation: true,
            dismiss_on_mouseleave: open_mode == DropdownOpenMode::Hover,
            class,
            on_dismiss: move |_| on_dismiss.call(()),
            DropdownTrigger {
                id,
                aria_describedby,
                label,
                on_primary,
                truncate,
                title,
                open,
                active,
                disabled,
                open_mode,
                hover_delay_ms,
                class: trigger_class,
                leading,
                trailing: rsx! {
                    {trailing}
                    if open_mode == DropdownOpenMode::Click {
                        DropdownToggleIndicator { open, always_visible: always_show_indicator }
                    }
                },
                on_hover_open: move |_| {
                    on_open_change.call(true);
                },
                onclick: move |_| {
                    on_open_change.call(!open);
                },
            }
            if open {
                DropdownPopup {
                    align,
                    placement,
                    match_width,
                    horizontal_inset,
                    gap,
                    class: popup_class,
                    {children}
                }
            }
        }
    }
}
