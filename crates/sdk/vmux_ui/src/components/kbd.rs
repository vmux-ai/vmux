use dioxus::prelude::*;

use crate::cn::cn;

const KBD_BASE: &str = "inline-flex items-center justify-center rounded-md font-mono leading-none";
const KBD_DEFAULT: &str = "border border-foreground/10 bg-foreground/[0.06] px-1.5 py-0.5 text-[10px] font-semibold text-foreground";
const KBD_EMPHASIZED: &str =
    "bg-foreground/[0.09] px-1.5 py-1 text-[11px] font-semibold text-foreground";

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
    #[props(default = "px-0.5 text-[11px] text-muted-foreground/55".to_string())]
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
