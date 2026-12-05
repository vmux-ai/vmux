use crate::components::icon::Icon;
use crate::primitives::Attributes;
use dioxus::prelude::*;

const CHECKBOX_INDICATOR: &str = "flex items-center justify-center";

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
                "size-4 box-border cursor-pointer rounded border-0 bg-card p-0 text-muted-foreground shadow-[inset_0_0_0_1px_var(--primary)] data-[state=checked]:bg-[image:var(--primary-gradient)] data-[state=checked]:text-primary-foreground data-[state=checked]:shadow-none data-[disabled=true]:cursor-not-allowed data-[disabled=true]:opacity-50 focus-visible:shadow-[0_0_0_2px_var(--ring)]"
            }
            Self::Neutral => {
                "size-4 box-border cursor-pointer rounded border-0 bg-card p-0 text-muted-foreground ring-1 ring-inset ring-foreground/25 data-[state=checked]:bg-foreground/75 data-[state=checked]:text-background data-[state=checked]:ring-transparent data-[disabled=true]:cursor-not-allowed data-[disabled=true]:opacity-50 focus-visible:ring-2 focus-visible:ring-ring"
            }
        }
    }
}

#[component]
pub fn Checkbox(
    checked: bool,
    #[props(default)] tone: CheckboxTone,
    #[props(default)] disabled: bool,
    #[props(default)] on_checked_change: Option<EventHandler<bool>>,
    #[props(extends = GlobalAttributes)] attributes: Vec<Attribute>,
) -> Element {
    let state = if checked { "checked" } else { "unchecked" };
    let aria_checked = if checked { "true" } else { "false" };
    let merged = Attributes::new().class(tone.classes()).merge(attributes);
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
                    handler.call(!checked);
                }
            },
            ..merged,
            span {
                class: CHECKBOX_INDICATOR,
                if checked {
                    Icon {
                        width: "1rem",
                        height: "1rem",
                        path { d: "M5 13l4 4L19 7" }
                    }
                }
            }
        }
    }
}
