use crate::cn::cn;
use crate::components::icon::Icon;
use crate::primitives::Attributes;
use dioxus::prelude::*;

const CHECKBOX_BASE: &str = "group relative inline-flex size-4 shrink-0 box-border cursor-pointer items-center justify-center rounded-[5px] border p-0 transition-[background-color,border-color,box-shadow,transform] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] active:scale-[0.93] disabled:active:scale-100 motion-reduce:transition-none motion-reduce:active:scale-100 data-[disabled=true]:cursor-not-allowed data-[disabled=true]:opacity-45 focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 focus-visible:ring-offset-2 focus-visible:ring-offset-background";

const CHECKBOX_INDICATOR: &str = "pointer-events-none flex items-center justify-center transition-[transform,opacity] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none";

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum CheckboxTone {
    #[default]
    Primary,
    Neutral,
}

impl CheckboxTone {
    fn classes(self) -> &'static str {
        match self {
            Self::Primary => {
                "border-control-border bg-control-bg text-primary-foreground shadow-xs hover:border-control-border-hover data-[state=checked]:border-primary data-[state=checked]:bg-primary data-[state=checked]:shadow-[0_1px_2px_rgba(0,0,0,0.1)] data-[state=indeterminate]:border-primary data-[state=indeterminate]:bg-primary"
            }
            Self::Neutral => {
                "border-control-border bg-control-bg text-background shadow-xs hover:border-control-border-hover data-[state=checked]:border-foreground/80 data-[state=checked]:bg-foreground/80 data-[state=indeterminate]:border-foreground/80 data-[state=indeterminate]:bg-foreground/80"
            }
        }
    }
}

#[component]
pub fn Checkbox(
    checked: bool,
    #[props(default)] indeterminate: bool,
    #[props(default)] tone: CheckboxTone,
    #[props(default)] disabled: bool,
    #[props(default)] on_checked_change: Option<EventHandler<bool>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let state = if indeterminate {
        "indeterminate"
    } else if checked {
        "checked"
    } else {
        "unchecked"
    };
    let aria_checked = if indeterminate {
        "mixed"
    } else if checked {
        "true"
    } else {
        "false"
    };
    let merged = Attributes::new()
        .class(cn([CHECKBOX_BASE, tone.classes()]))
        .merge(attributes);
    let indicator_state = if checked || indeterminate {
        "scale-100 opacity-100"
    } else {
        "scale-50 opacity-0"
    };
    rsx! {
        button {
            r#type: "button",
            role: "checkbox",
            aria_checked: aria_checked,
            "data-state": state,
            "data-disabled": disabled,
            disabled,
            onclick: move |_| {
                if !disabled
                    && let Some(handler) = on_checked_change
                {
                    handler.call(indeterminate || !checked);
                }
            },
            ..merged,
            span {
                "data-slot": "checkbox-indicator",
                class: cn([CHECKBOX_INDICATOR, indicator_state]),
                Icon {
                    stroke_width: 2.75,
                    class: "size-3",
                    if indeterminate {
                        path { d: "M6 12h12" }
                    } else {
                        path { d: "M5 12.5 9.5 17 19 7.5" }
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
    fn CheckboxProbe() -> Element {
        rsx! {
            Checkbox { checked: true }
            Checkbox { checked: false, tone: CheckboxTone::Neutral }
        }
    }

    #[test]
    fn checkbox_renders_checked_and_unchecked_states_with_indicator() {
        let mut dom = VirtualDom::new(CheckboxProbe);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-state=\"checked\""), "html: {html}");
        assert!(html.contains("data-state=\"unchecked\""), "html: {html}");
        assert!(
            html.contains("data-slot=\"checkbox-indicator\""),
            "html: {html}"
        );
    }
}
