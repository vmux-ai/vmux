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
                        let is_rtl = crate::i18n::Locale::current().direction()
                            == unic_langid::CharacterDirection::RTL;
                        let next = match event.key() {
                            Key::ArrowUp => Some(current + step_size),
                            Key::ArrowDown => Some(current - step_size),
                            Key::ArrowRight => {
                                Some(if is_rtl { current - step_size } else { current + step_size })
                            }
                            Key::ArrowLeft => {
                                Some(if is_rtl { current + step_size } else { current - step_size })
                            }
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
                    class: "pointer-events-none absolute top-1/2 size-4 -translate-x-1/2 rtl:translate-x-1/2 -translate-y-1/2 rounded-full border border-border-strong bg-popover shadow-sm transition-[inset-inline-start,transform,box-shadow] duration-75 ease-out peer-hover:scale-105 peer-active:scale-110 peer-focus-visible:ring-2 peer-focus-visible:ring-ring/50 peer-focus-visible:ring-offset-2 peer-focus-visible:ring-offset-background motion-reduce:transition-none",
                    style: "inset-inline-start:{pct:.2}%;",
                }
            }
            if show_value {
                span { class: "w-11 shrink-0 text-right font-mono text-ui-xs tabular-nums text-muted-foreground", "{formatted_value}" }
            }
        }
    }
}

#[component]
pub fn RangeSlider(
    start: f64,
    end: f64,
    #[props(default = 0.0)] min: f64,
    #[props(default = 100.0)] max: f64,
    #[props(default = 1.0)] step: f64,
    #[props(default)] disabled: bool,
    #[props(default)] show_value: bool,
    #[props(default)] unit: String,
    on_start_change: EventHandler<f64>,
    on_end_change: EventHandler<f64>,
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
    let raw_start = scale.clamp_snap(start);
    let raw_end = scale.clamp_snap(end);
    let (cur_start, cur_end) = if raw_start <= raw_end {
        (raw_start, raw_end)
    } else {
        (raw_end, raw_start)
    };
    let start_pct = ((cur_start - lo) / span * 100.0).clamp(0.0, 100.0);
    let end_pct = ((cur_end - lo) / span * 100.0).clamp(0.0, 100.0);
    let width_pct = (end_pct - start_pct).max(0.0);
    let readout = if step_size.fract() == 0.0 {
        format!("{:.0}–{:.0}{unit}", cur_start, cur_end)
    } else {
        format!("{:.1}–{:.1}{unit}", cur_start, cur_end)
    };

    let start_z = if start_pct > 50.0 { "z-30" } else { "z-10" };
    let thumb_classes = "pointer-events-none absolute inset-0 h-full w-full appearance-none bg-transparent [&::-webkit-slider-thumb]:pointer-events-auto [&::-webkit-slider-thumb]:size-4 [&::-webkit-slider-thumb]:cursor-pointer [&::-webkit-slider-thumb]:appearance-none [&::-webkit-slider-thumb]:rounded-full [&::-webkit-slider-thumb]:border [&::-webkit-slider-thumb]:border-border-strong [&::-webkit-slider-thumb]:bg-popover [&::-webkit-slider-thumb]:shadow-sm [&::-moz-range-thumb]:pointer-events-auto [&::-moz-range-thumb]:size-4 [&::-moz-range-thumb]:cursor-pointer [&::-moz-range-thumb]:appearance-none [&::-moz-range-thumb]:rounded-full [&::-moz-range-thumb]:border [&::-moz-range-thumb]:border-border-strong [&::-moz-range-thumb]:bg-popover [&::-moz-range-thumb]:shadow-sm focus:outline-none focus-visible:[&::-webkit-slider-thumb]:ring-2 focus-visible:[&::-webkit-slider-thumb]:ring-ring/50 focus-visible:[&::-moz-range-thumb]:ring-2 focus-visible:[&::-moz-range-thumb]:ring-ring/50";

    rsx! {
        div {
            "data-slot": "range-slider",
            "data-disabled": disabled.then_some("true"),
            class: cn(["flex w-full items-center gap-3", class.as_str()]),
            div { class: "relative flex h-6 min-w-0 flex-1 items-center",
                div { class: "pointer-events-none relative h-1.5 w-full overflow-hidden rounded-full bg-surface-active",
                    div {
                        class: "absolute inset-y-0 rounded-full bg-primary transition-[inset-inline-start,width] duration-75 ease-out motion-reduce:transition-none",
                        style: "inset-inline-start:{start_pct:.2}%;width:{width_pct:.2}%;",
                    }
                }
                input {
                    r#type: "range",
                    min: "{lo}",
                    max: "{hi}",
                    step: "{step_size}",
                    value: "{cur_start}",
                    disabled,
                    aria_valuemin: "{lo}",
                    aria_valuemax: "{cur_end}",
                    aria_valuenow: "{cur_start}",
                    class: cn([thumb_classes, start_z]),
                    oninput: move |event: FormEvent| {
                        if !disabled
                            && let Ok(parsed) = event.value().parse::<f64>()
                            && parsed.is_finite()
                        {
                            on_start_change.call(scale.clamp_snap(parsed).min(cur_end));
                        }
                    },
                    onkeydown: move |event: KeyboardEvent| {
                        if disabled {
                            return;
                        }
                        let next = match event.key() {
                            Key::ArrowRight | Key::ArrowUp => Some(cur_start + step_size),
                            Key::ArrowLeft | Key::ArrowDown => Some(cur_start - step_size),
                            Key::PageUp => Some(cur_start + step_size * 10.0),
                            Key::PageDown => Some(cur_start - step_size * 10.0),
                            Key::Home => Some(lo),
                            Key::End => Some(cur_end),
                            _ => None,
                        };
                        if let Some(target) = next {
                            event.prevent_default();
                            on_start_change.call(scale.clamp_snap(target).min(cur_end));
                        }
                    },
                }
                input {
                    r#type: "range",
                    min: "{lo}",
                    max: "{hi}",
                    step: "{step_size}",
                    value: "{cur_end}",
                    disabled,
                    aria_valuemin: "{cur_start}",
                    aria_valuemax: "{hi}",
                    aria_valuenow: "{cur_end}",
                    class: cn([thumb_classes, "z-20"]),
                    oninput: move |event: FormEvent| {
                        if !disabled
                            && let Ok(parsed) = event.value().parse::<f64>()
                            && parsed.is_finite()
                        {
                            on_end_change.call(scale.clamp_snap(parsed).max(cur_start));
                        }
                    },
                    onkeydown: move |event: KeyboardEvent| {
                        if disabled {
                            return;
                        }
                        let next = match event.key() {
                            Key::ArrowRight | Key::ArrowUp => Some(cur_end + step_size),
                            Key::ArrowLeft | Key::ArrowDown => Some(cur_end - step_size),
                            Key::PageUp => Some(cur_end + step_size * 10.0),
                            Key::PageDown => Some(cur_end - step_size * 10.0),
                            Key::Home => Some(cur_start),
                            Key::End => Some(hi),
                            _ => None,
                        };
                        if let Some(target) = next {
                            event.prevent_default();
                            on_end_change.call(scale.clamp_snap(target).max(cur_start));
                        }
                    },
                }
            }
            if show_value {
                span { class: "w-16 shrink-0 text-right font-mono text-ui-xs tabular-nums text-muted-foreground", "{readout}" }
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
