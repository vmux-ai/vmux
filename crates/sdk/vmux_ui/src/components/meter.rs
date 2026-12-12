use crate::cn::cn;
use crate::i18n::translate;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpinnerSize {
    Xs,
    #[default]
    Sm,
    Md,
    Lg,
}

impl SpinnerSize {
    fn class(self) -> &'static str {
        match self {
            Self::Xs => "size-3",
            Self::Sm => "size-4",
            Self::Md => "size-5",
            Self::Lg => "size-6",
        }
    }
}

#[component]
pub fn Spinner(
    #[props(default)] size: SpinnerSize,
    #[props(default)] aria_label: String,
    #[props(default)] class: String,
) -> Element {
    let label = if aria_label.is_empty() {
        translate("common-loading")
    } else {
        aria_label
    };
    rsx! {
        span {
            role: "status",
            aria_label: "{label}",
            "data-slot": "spinner",
            class: cn(["inline-flex shrink-0 items-center justify-center", class.as_str()]),
            svg {
                "aria-hidden": "true",
                class: cn(["animate-spin text-current motion-reduce:animate-none", size.class()]),
                view_box: "0 0 24 24",
                fill: "none",
                circle {
                    class: "opacity-20",
                    cx: "12",
                    cy: "12",
                    r: "9",
                    stroke: "currentColor",
                    stroke_width: "2.5",
                }
                path {
                    d: "M12 3a9 9 0 0 1 9 9",
                    stroke: "currentColor",
                    stroke_width: "2.5",
                    stroke_linecap: "round",
                }
            }
        }
    }
}

#[component]
pub fn Meter(
    value: f64,
    #[props(default = 0.0)] min: f64,
    #[props(default = 100.0)] max: f64,
    #[props(default)] label: String,
    #[props(default)] value_text: String,
    #[props(default)] warning_threshold: Option<f64>,
    #[props(default)] danger_threshold: Option<f64>,
    #[props(default)] class: String,
) -> Element {
    let safe_min = if min.is_finite() { min } else { 0.0 };
    let safe_max = if max.is_finite() { max } else { 100.0 };
    let (lo, hi) = if safe_min <= safe_max {
        (safe_min, safe_max)
    } else {
        (safe_max, safe_min)
    };
    let safe_value = if value.is_finite() { value } else { lo };
    let clamped = safe_value.clamp(lo, hi);
    let span = hi - lo;
    let pct = if span.is_finite() && span > 0.0 {
        ((clamped - lo) / span * 100.0).clamp(0.0, 100.0)
    } else {
        0.0
    };
    let fill_tone = if danger_threshold.is_some_and(|limit| clamped >= limit) {
        "bg-destructive"
    } else if warning_threshold.is_some_and(|limit| clamped >= limit) {
        "bg-warning"
    } else {
        "bg-primary"
    };

    rsx! {
        div {
            "data-slot": "meter",
            class: cn(["flex w-full flex-col gap-1.5", class.as_str()]),
            if !label.is_empty() || !value_text.is_empty() {
                div { class: "flex items-center justify-between gap-2 text-ui-xs",
                    span { class: "font-medium text-foreground", "{label}" }
                    span { class: "font-mono tabular-nums text-muted-foreground", "{value_text}" }
                }
            }
            div {
                role: "meter",
                aria_valuemin: "{lo}",
                aria_valuemax: "{hi}",
                aria_valuenow: "{clamped}",
                aria_valuetext: (!value_text.is_empty()).then_some(value_text),
                aria_label: (!label.is_empty()).then_some(label),
                class: "h-2 w-full overflow-hidden rounded-full bg-surface-active",
                div {
                    class: cn([
                        "h-full rounded-full transition-[width] duration-200 ease-[var(--ease-out)] motion-reduce:transition-none",
                        fill_tone,
                    ]),
                    style: "width:{pct:.2}%;",
                }
            }
        }
    }
}

#[component]
pub fn VisuallyHidden(children: Element) -> Element {
    rsx! {
        span { class: "sr-only", {children} }
    }
}

#[component]
pub fn LiveAnnouncer(message: String, #[props(default)] assertive: bool) -> Element {
    rsx! {
        div {
            role: if assertive { "alert" } else { "status" },
            aria_live: if assertive { "assertive" } else { "polite" },
            aria_atomic: "true",
            class: "sr-only",
            "{message}"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn MeterSpinnerDemo() -> Element {
        rsx! {
            Meter {
                value: 82.0,
                label: "Disk usage".to_string(),
                value_text: "82%".to_string(),
                warning_threshold: Some(75.0),
                danger_threshold: Some(90.0),
            }
            Spinner { size: SpinnerSize::Md }
            VisuallyHidden { "Hidden label" }
            LiveAnnouncer { message: "Saved".to_string() }
        }
    }

    #[test]
    fn meter_spinner_and_announcer_render_accessible_roles() {
        let mut dom = VirtualDom::new(MeterSpinnerDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"meter\""), "{html}");
        assert!(html.contains("bg-warning"), "{html}");
        assert!(html.contains("role=\"status\""), "{html}");
        assert!(html.contains("sr-only"), "{html}");
        assert!(html.contains("aria-live=\"polite\""), "{html}");
    }
}
