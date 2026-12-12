use dioxus::prelude::*;

use crate::cn::cn;

const KBD_BASE: &str =
    "inline-flex select-none items-center justify-center rounded-[5px] font-mono leading-none";
const KBD_DEFAULT: &str = "border border-border bg-card px-1.5 py-0.5 text-ui-xxs font-medium text-foreground-secondary shadow-[0_1px_0_rgba(0,0,0,0.06)]";
const KBD_EMPHASIZED: &str = "border border-border bg-card px-1.5 py-1 text-ui-xs font-semibold text-foreground shadow-[0_1px_0_rgba(0,0,0,0.08)]";

#[component]
pub fn Kbd(
    label: String,
    #[props(default)] emphasized: bool,
    #[props(default)] class: String,
) -> Element {
    let variant = if emphasized {
        KBD_EMPHASIZED
    } else {
        KBD_DEFAULT
    };
    let merged = cn([KBD_BASE, variant, class.as_str()]);
    rsx! {
        kbd { class: merged, "{label}" }
    }
}

#[component]
pub fn KeySequence(
    keys: Vec<String>,
    #[props(default)] separator: String,
    #[props(default)] emphasized: bool,
    #[props(default)] class: String,
    #[props(default)] key_class: String,
    #[props(default = "px-0.5 text-ui-xs text-muted-foreground/55".to_string())]
    separator_class: String,
) -> Element {
    let container_class = cn(["inline-flex items-center gap-1", class.as_str()]);
    rsx! {
        span { class: container_class,
            for (index, keycap) in keys.into_iter().enumerate() {
                if index > 0 && !separator.is_empty() {
                    span { class: "{separator_class}", "{separator}" }
                }
                Kbd { label: keycap, emphasized, class: key_class.clone() }
            }
        }
    }
}
