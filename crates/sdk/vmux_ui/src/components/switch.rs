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
            Self::Sm => "h-5 w-9 p-0.5",
            Self::Md => "h-6 w-11 p-0.5",
        }
    }

    fn thumb(self) -> &'static str {
        match self {
            Self::Sm => {
                "size-4 group-data-[state=checked]:translate-x-4 rtl:group-data-[state=checked]:-translate-x-4"
            }
            Self::Md => {
                "size-5 group-data-[state=checked]:translate-x-5 rtl:group-data-[state=checked]:-translate-x-5"
            }
        }
    }
}

const SWITCH: &str = "group relative inline-flex shrink-0 cursor-pointer items-center rounded-full border-0 bg-foreground/[0.15] ring-1 ring-inset ring-foreground/[0.08] transition-[background-color,box-shadow] duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] hover:bg-foreground/[0.22] data-[state=checked]:bg-primary data-[state=checked]:ring-transparent data-[state=checked]:hover:bg-primary/90 data-[disabled=true]:cursor-not-allowed data-[disabled=true]:opacity-45 motion-reduce:transition-none focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/50 focus-visible:ring-offset-2 focus-visible:ring-offset-background";

const SWITCH_THUMB: &str = "pointer-events-none block translate-x-0 rounded-full bg-card shadow-[0_1px_3px_rgba(0,0,0,0.22),0_0_0_0.5px_rgba(0,0,0,0.06)] transition-[transform,background-color,box-shadow] duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] will-change-transform group-active:scale-95 group-data-[state=checked]:bg-primary-foreground motion-reduce:transition-none motion-reduce:group-active:scale-100";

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
    #[props(default)]
    pub children: Option<Element>,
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
            if let Some(children) = props.children {
                {children}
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
        span { "data-slot": "switch-thumb", ..merged, {props.children} }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn DefaultSwitchProbe() -> Element {
        rsx! {
            Switch { checked: Some(true) }
        }
    }

    #[component]
    fn CustomThumbSwitchProbe() -> Element {
        rsx! {
            Switch { checked: Some(false),
                SwitchThumb { "data-custom": "yes" }
            }
        }
    }

    #[test]
    fn switch_renders_default_thumb_when_children_are_omitted() {
        let mut dom = VirtualDom::new(DefaultSwitchProbe);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"switch\""), "html: {html}");
        assert!(html.contains("data-slot=\"switch-thumb\""), "html: {html}");
    }

    #[test]
    fn switch_preserves_explicit_custom_thumb_children() {
        let mut dom = VirtualDom::new(CustomThumbSwitchProbe);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-custom=\"yes\""), "html: {html}");
    }
}
