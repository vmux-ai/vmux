use crate::cn::cn;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

#[component]
pub fn NumberField(
    value: f64,
    #[props(default = 0.0)] min: f64,
    #[props(default = 100.0)] max: f64,
    #[props(default = 1.0)] step: f64,
    #[props(default = 0)] precision: u8,
    #[props(default)] unit: String,
    #[props(default)] disabled: bool,
    #[props(default)] aria_label: String,
    on_change: EventHandler<f64>,
    #[props(default)] class: String,
) -> Element {
    let safe_min = if min.is_finite() { min } else { 0.0 };
    let safe_max = if max.is_finite() { max } else { 100.0 };
    let (lo, hi) = if safe_min <= safe_max {
        (safe_min, safe_max)
    } else {
        (safe_max, safe_min)
    };
    let step_size = if step.is_finite() && step > 0.0 {
        step
    } else {
        1.0
    };
    let clamped_prec = precision.min(6);
    let factor = 10_f64.powi(i32::from(clamped_prec));
    let clamp_round = move |raw: f64| -> f64 {
        let safe_value = if raw.is_finite() { raw } else { lo };
        let clamped = safe_value.clamp(lo, hi);
        ((clamped * factor).round() / factor).clamp(lo, hi)
    };
    let current = clamp_round(value);
    let prec = usize::from(clamped_prec);
    let formatted = format!("{current:.prec$}");
    let mut draft = use_signal(|| None::<String>);
    let display_value = draft().unwrap_or_else(|| formatted.clone());
    let at_min = current <= lo;
    let at_max = current >= hi;

    rsx! {
        div {
            "data-slot": "number-field",
            "data-disabled": disabled.then_some("true"),
            class: cn([
                "inline-flex h-8 items-center overflow-hidden rounded-lg border border-control-border bg-control-bg text-ui text-foreground shadow-xs transition-[border-color,box-shadow] duration-150 focus-within:border-control-border-focus focus-within:ring-1 focus-within:ring-border-strong",
                class.as_str(),
            ]),
            button {
                r#type: "button",
                disabled: disabled || at_min,
                aria_label: translate("common-decrease"),
                class: "inline-flex h-full w-7 shrink-0 cursor-pointer items-center justify-center border-e border-border-subtle text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-40",
                onclick: move |_| {
                    if !disabled {
                        on_change.call(clamp_round(current - step_size));
                    }
                },
                LineIconView { icon: LineIcon::Minus, class: "size-3.5".to_string() }
            }
            div { class: "flex min-w-0 flex-1 items-center justify-center gap-1 px-2",
                input {
                    r#type: "text",
                    inputmode: "decimal",
                    role: "spinbutton",
                    disabled,
                    value: "{display_value}",
                    aria_label: (!aria_label.is_empty()).then_some(aria_label),
                    aria_valuemin: "{lo}",
                    aria_valuemax: "{hi}",
                    aria_valuenow: "{current}",
                    class: "w-14 border-0 bg-transparent text-center font-mono text-ui-sm tabular-nums text-foreground outline-none disabled:cursor-not-allowed",
                    oninput: move |event: FormEvent| {
                        draft.set(Some(event.value()));
                    },
                    onblur: move |_| {
                        draft.set(None);
                    },
                    onchange: move |event: FormEvent| {
                        draft.set(None);
                        if let Ok(parsed) = event.value().trim().parse::<f64>()
                            && parsed.is_finite()
                        {
                            on_change.call(clamp_round(parsed));
                        }
                    },
                    onkeydown: move |event: KeyboardEvent| {
                        if disabled {
                            return;
                        }
                        let next = match event.key() {
                            Key::ArrowUp => Some(current + step_size),
                            Key::ArrowDown => Some(current - step_size),
                            Key::PageUp => Some(current + step_size * 10.0),
                            Key::PageDown => Some(current - step_size * 10.0),
                            Key::Home => Some(lo.min(hi)),
                            Key::End => Some(lo.max(hi)),
                            _ => None,
                        };
                        if let Some(target) = next {
                            event.prevent_default();
                            on_change.call(clamp_round(target));
                        }
                    },
                }
                if !unit.is_empty() {
                    span { class: "shrink-0 font-mono text-ui-xs text-muted-foreground", "{unit}" }
                }
            }
            button {
                r#type: "button",
                disabled: disabled || at_max,
                aria_label: translate("common-increase"),
                class: "inline-flex h-full w-7 shrink-0 cursor-pointer items-center justify-center border-s border-border-subtle text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-inset focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-40",
                onclick: move |_| {
                    if !disabled {
                        on_change.call(clamp_round(current + step_size));
                    }
                },
                LineIconView { icon: LineIcon::Plus, class: "size-3.5".to_string() }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn NumberFieldDemo() -> Element {
        rsx! {
            NumberField {
                aria_label: "Font size".to_string(),
                value: 14.0,
                min: 8.0,
                max: 32.0,
                step: 1.0,
                unit: "px".to_string(),
                on_change: move |_| {},
            }
        }
    }

    #[test]
    fn number_field_renders_spinbutton_aria_and_unit() {
        let mut dom = VirtualDom::new(NumberFieldDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"spinbutton\""), "{html}");
        assert!(html.contains("aria-valuenow=\"14\""), "{html}");
        assert!(html.contains("px"), "{html}");
    }
}
