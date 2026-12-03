use crate::primitives::Attributes;
use dioxus::prelude::*;

#[derive(Props, Clone, PartialEq)]
pub struct ProgressProps {
    pub value: ReadSignal<Option<f64>>,
    #[props(default = ReadSignal::new(Signal::new(100.0)))]
    pub max: ReadSignal<f64>,
    #[props(extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[derive(Props, Clone, PartialEq)]
pub struct ProgressIndicatorProps {
    #[props(extends = GlobalAttributes)]
    pub attributes: Vec<Attribute>,
    pub children: Element,
}

#[component]
pub fn LoadingIcon(#[props(default = "size-4".to_string())] class: String) -> Element {
    rsx! {
        svg {
            class: "loading-icon inline-block shrink-0 {class}",
            view_box: "0 0 20 20",
            fill: "none",
            stroke: "currentColor",
            "aria-hidden": "true",
            circle {
                cx: "10",
                cy: "10",
                r: "7",
                stroke_width: "1.75",
                stroke_linecap: "round",
            }
        }
    }
}

#[component]
pub fn Progress(props: ProgressProps) -> Element {
    let value = (props.value)();
    let max = (props.max)().max(f64::EPSILON);
    let state = match value {
        Some(v) if v >= max => "complete",
        Some(_) => "loading",
        None => "indeterminate",
    };
    let percentage = value.map(|v| ((v / max).clamp(0.0, 1.0)) * 100.0);
    let style = match percentage {
        Some(pct) => format!("--progress-value:{pct}%;"),
        None => String::new(),
    };
    let mut base = Attributes::new()
        .class("group relative h-1.5 w-full overflow-hidden rounded-full bg-foreground/10");
    if !style.is_empty() {
        base = base.style(style);
    }
    let merged = base.merge(props.attributes);
    rsx! {
        div {
            role: "progressbar",
            aria_valuemin: "0",
            aria_valuemax: "{max}",
            aria_valuenow: value.map(|v| v.to_string()),
            "data-state": state,
            ..merged,
            {props.children}
        }
    }
}

#[component]
pub fn ProgressIndicator(props: ProgressIndicatorProps) -> Element {
    let merged = Attributes::new()
        .class("h-full w-[var(--progress-value,0%)] rounded-full bg-primary transition-[width] duration-200 group-data-[state=indeterminate]:w-1/3 group-data-[state=indeterminate]:animate-[update-indeterminate_1.2s_ease-in-out_infinite]")
        .merge(props.attributes);
    rsx! {
        div { ..merged, {props.children} }
    }
}
