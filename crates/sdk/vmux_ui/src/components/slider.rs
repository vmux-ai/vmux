use crate::cn::cn;
use dioxus::prelude::*;

#[derive(Clone, Copy)]
struct SliderScale {
    min: f64,
    max: f64,
    step: f64,
}

impl SliderScale {
    fn clamp_snap(self, value: f64) -> f64 {
        let step = if self.step.is_finite() && self.step > 0.0 {
            self.step
        } else {
            1.0
        };
        let safe_value = if value.is_finite() { value } else { self.min };
        let clamped = safe_value.clamp(self.min, self.max);
        let steps = ((clamped - self.min) / step).round();
        (self.min + steps * step).clamp(self.min, self.max)
    }
}

#[component]
pub fn Slider(
    value: f64,
    #[props(default = 0.0)] min: f64,
    #[props(default = 100.0)] max: f64,
    #[props(default = 1.0)] step: f64,
    #[props(default)] disabled: bool,
    #[props(default)] aria_label: String,
    #[props(default)] show_value: bool,
    #[props(default)] unit: String,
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
    let scale = SliderScale {
        min: lo,
        max: hi,
        step: step_size,
    };
    let span = (hi - lo).max(f64::EPSILON);
    let current = scale.clamp_snap(value);
    let pct = ((current - lo) / span * 100.0).clamp(0.0, 100.0);
    let formatted_value = if step_size.fract() == 0.0 {
        format!("{:.0}{unit}", current)
    } else {
        format!("{:.1}{unit}", current)
    };

    rsx! {
        div {
            "data-slot": "slider",
            "data-disabled": disabled.then_some("true"),
            class: cn(["flex w-full items-center gap-3", class.as_str()]),
            div { class: "relative flex h-6 min-w-0 flex-1 items-center",
                input {
                    r#type: "range",
                    min: "{lo}",
                    max: "{hi}",
                    step: "{step_size}",
                    value: "{current}",
                    disabled,
                    aria_label: (!aria_label.is_empty()).then_some(aria_label),
                    aria_valuemin: "{lo}",
                    aria_valuemax: "{hi}",
                    aria_valuenow: "{current}",
                    class: "peer absolute inset-0 z-10 h-full w-full cursor-pointer opacity-0 disabled:cursor-not-allowed",
                    oninput: move |event: FormEvent| {
                        if disabled {
                            return;
                        }
                        if let Ok(parsed) = event.value().parse::<f64>()
                            && parsed.is_finite()
                        {
                            on_change.call(scale.clamp_snap(parsed));
                        }
                    },
                    onkeydown: move |event: KeyboardEvent| {
                        if disabled {
                            return;
                        }
                        let next = match event.key() {
                            Key::ArrowRight | Key::ArrowUp => Some(current + step_size),
                            Key::ArrowLeft | Key::ArrowDown => Some(current - step_size),
                            Key::PageUp => Some(current + step_size * 10.0),
                            Key::PageDown => Some(current - step_size * 10.0),
                            Key::Home => Some(lo),
                            Key::End => Some(hi),
                            _ => None,
                        };
                        if let Some(target) = next {
                            event.prevent_default();
                            on_change.call(scale.clamp_snap(target));
                        }
                    },
                }
                div { class: "pointer-events-none relative h-1.5 w-full overflow-hidden rounded-full bg-surface-active",
                    div {
                        class: "h-full rounded-full bg-primary transition-[width] duration-75 ease-out motion-reduce:transition-none",
                        style: "width:{pct:.2}%;",
                    }
                }
                span {
                    "aria-hidden": "true",
                    class: "pointer-events-none absolute top-1/2 size-4 -translate-x-1/2 -translate-y-1/2 rounded-full border border-border-strong bg-popover shadow-sm transition-[left,transform,box-shadow] duration-75 ease-out peer-hover:scale-105 peer-active:scale-110 peer-focus-visible:ring-2 peer-focus-visible:ring-ring/50 peer-focus-visible:ring-offset-2 peer-focus-visible:ring-offset-background motion-reduce:transition-none",
                    style: "left:{pct:.2}%;",
                }
            }
            if show_value {
                span { class: "w-11 shrink-0 text-right font-mono text-ui-xs tabular-nums text-muted-foreground", "{formatted_value}" }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn SliderDemo() -> Element {
        rsx! {
            Slider {
                aria_label: "Volume".to_string(),
                value: 64.0,
                min: 0.0,
                max: 100.0,
                step: 2.0,
                show_value: true,
                unit: "%".to_string(),
                on_change: move |_| {},
            }
        }
    }

    #[test]
    fn slider_renders_bounds_aria_values_and_formatted_readout() {
        let mut dom = VirtualDom::new(SliderDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("type=\"range\""), "{html}");
        assert!(
            html.find("type=\"range\"").unwrap() < html.find("peer-focus-visible:").unwrap(),
            "peer range input must precede peer-focus-visible thumb in DOM order: {html}"
        );
        assert!(html.contains("aria-valuemin=\"0\""), "{html}");
        assert!(html.contains("aria-valuemax=\"100\""), "{html}");
        assert!(html.contains("aria-valuenow=\"64\""), "{html}");
        assert!(html.contains("64%"), "{html}");
    }

    #[component]
    fn SliderNanDemo() -> Element {
        rsx! {
            Slider {
                value: f64::NAN,
                min: f64::NAN,
                max: f64::NAN,
                step: f64::NAN,
                show_value: true,
                unit: "%".to_string(),
                on_change: move |_| {},
            }
        }
    }

    #[test]
    fn slider_sanitizes_non_finite_bounds_and_value() {
        let mut dom = VirtualDom::new(SliderNanDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(!html.contains("NaN"), "{html}");
        assert!(html.contains("aria-valuenow=\"0\""), "{html}");
    }
}
