use dioxus::prelude::*;

use crate::components::select::SelectOptionItem;
use crate::theme::ThemePreset;

#[component]
pub fn ThemePresetPicker(
    value: String,
    options: Vec<SelectOptionItem>,
    onselect: EventHandler<String>,
) -> Element {
    rsx! {
        div { class: "grid grid-cols-2 gap-2 sm:grid-cols-3",
            for option in options {
                ThemePresetSwatch {
                    key: "{option.value}",
                    preset_id: option.value.clone(),
                    label: option.label,
                    selected: option.value == value,
                    onselect,
                }
            }
        }
    }
}

#[component]
fn ThemePresetSwatch(
    preset_id: String,
    label: String,
    selected: bool,
    onselect: EventHandler<String>,
) -> Element {
    let swatch = preset_id
        .parse::<ThemePreset>()
        .unwrap_or_default()
        .swatch();
    let [lb_r, lb_g, lb_b] = swatch.light_bg;
    let [db_r, db_g, db_b] = swatch.dark_bg;
    let [ac_r, ac_g, ac_b] = swatch.accent;
    let class = if selected {
        "flex cursor-pointer items-center gap-2.5 rounded-lg border border-primary bg-surface-hover px-2.5 py-2 text-left text-xs font-medium text-foreground transition-colors"
    } else {
        "flex cursor-pointer items-center gap-2.5 rounded-lg border border-border bg-card px-2.5 py-2 text-left text-xs font-medium text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            aria_pressed: if selected { "true" } else { "false" },
            class: "{class}",
            onclick: move |_| onselect.call(preset_id.clone()),
            span { class: "flex shrink-0 items-center -space-x-1",
                span {
                    class: "h-3.5 w-3.5 rounded-full border border-border-strong",
                    style: "background: rgb({lb_r}, {lb_g}, {lb_b});",
                }
                span {
                    class: "h-3.5 w-3.5 rounded-full border border-border-strong",
                    style: "background: rgb({db_r}, {db_g}, {db_b});",
                }
                span {
                    class: "h-3.5 w-3.5 rounded-full border border-border-strong",
                    style: "background: rgb({ac_r}, {ac_g}, {ac_b});",
                }
            }
            span { class: "truncate", "{label}" }
        }
    }
}
