use crate::primitives::{Attributes, ControlledState};
use dioxus::prelude::*;

const SWITCH: &str = "group relative h-6 w-10 cursor-pointer rounded-full border-0 bg-muted shadow-[inset_0_0_0_1px_var(--border)] transition-colors hover:bg-muted/70 data-[state=checked]:bg-[image:var(--primary-gradient)] data-[state=checked]:shadow-none data-[disabled=true]:cursor-not-allowed data-[disabled=true]:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background";

const SWITCH_THUMB: &str = "absolute left-0.5 top-0.5 block size-5 rounded-full bg-foreground/80 shadow-sm transition-transform will-change-transform group-data-[state=checked]:translate-x-4 group-data-[state=checked]:bg-primary-foreground";

#[derive(Props, Clone, PartialEq)]
pub struct SwitchProps {
    pub checked: ReadSignal<Option<bool>>,
    #[props(default = false)]
    pub default_checked: bool,
    #[props(default = ReadSignal::new(Signal::new(false)))]
    pub disabled: ReadSignal<bool>,
    #[props(default)]
    pub required: ReadSignal<bool>,
    #[props(default)]
    pub name: ReadSignal<String>,
    #[props(default = ReadSignal::new(Signal::new(String::from("on"))))]
    pub value: ReadSignal<String>,
    #[props(default)]
    pub on_checked_change: Callback<bool>,
    #[props(extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct SwitchThumbProps {
    #[props(extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[component]
pub fn Switch(props: SwitchProps) -> Element {
    let (checked, set_checked) = ControlledState::use_state(
        props.checked,
        props.default_checked,
        props.on_checked_change,
    );
    let is_checked = checked();
    let is_disabled = (props.disabled)();
    let state = if is_checked { "checked" } else { "unchecked" };
    let aria_checked = if is_checked { "true" } else { "false" };
    let name = (props.name)();
    let value = (props.value)();
    let input_value = value.clone();
    let merged = Attributes::new().class(SWITCH).merge(props.attributes);
    rsx! {
        button {
            r#type: "button",
            role: "switch",
            aria_checked: aria_checked,
            aria_required: (props.required)(),
            "data-state": state,
            "data-disabled": is_disabled,
            disabled: is_disabled,
            value,
            onclick: move |_| {
                if !(props.disabled)() {
                    set_checked.call(!checked());
                }
            },
            ..merged,
            {props.children}
        }
        if !name.is_empty() {
            input {
                r#type: "checkbox",
                class: "sr-only pointer-events-none",
                aria_hidden: "true",
                tabindex: "-1",
                name,
                value: input_value,
                checked: is_checked,
                disabled: is_disabled,
            }
        }
    }
}

#[component]
pub fn SwitchThumb(props: SwitchThumbProps) -> Element {
    let merged = Attributes::new()
        .class(SWITCH_THUMB)
        .merge(props.attributes);
    rsx! {
        span { ..merged, {props.children} }
    }
}
