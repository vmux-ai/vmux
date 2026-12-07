use crate::cn::cn;
use crate::primitives::{Attributes, ControlledState};
use dioxus::prelude::*;

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum SwitchSize {
    Sm,
    #[default]
    Md,
}

impl SwitchSize {
    fn track(self) -> &'static str {
        match self {
            Self::Sm => "h-5 w-9",
            Self::Md => "h-6 w-10",
        }
    }

    fn thumb(self) -> &'static str {
        match self {
            Self::Sm => "size-4 group-data-[state=checked]:translate-x-4",
            Self::Md => "size-5 group-data-[state=checked]:translate-x-4",
        }
    }
}

const SWITCH: &str = "group relative inline-flex shrink-0 cursor-pointer items-center rounded-full border border-control-border bg-foreground/[0.14] transition-colors hover:bg-foreground/[0.20] data-[state=checked]:border-transparent data-[state=checked]:bg-[image:var(--primary-gradient)] data-[disabled=true]:cursor-not-allowed data-[disabled=true]:opacity-50 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background";

const SWITCH_THUMB: &str = "pointer-events-none block translate-x-0.5 rounded-full bg-background shadow-sm transition-transform will-change-transform group-data-[state=checked]:bg-primary-foreground";

#[derive(Props, Clone, PartialEq)]
pub struct SwitchProps {
    pub checked: ReadSignal<Option<bool>>,
    #[props(default = false)]
    pub default_checked: bool,
    #[props(default)]
    pub size: SwitchSize,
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
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    #[props(default = rsx! {})]
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct SwitchThumbProps {
    #[props(default)]
    pub size: SwitchSize,
    #[props(default, extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    #[props(default = rsx! {})]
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
    let merged = Attributes::new()
        .class(cn([SWITCH, props.size.track()]))
        .merge(props.attributes);
    let has_custom_children = props
        .children
        .as_ref()
        .is_ok_and(|node| !node.template.roots.is_empty());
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
            if has_custom_children {
                {props.children}
            } else {
                SwitchThumb { size: props.size }
            }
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
        .class(cn([SWITCH_THUMB, props.size.thumb()]))
        .merge(props.attributes);
    rsx! {
        span { ..merged, {props.children} }
    }
}
