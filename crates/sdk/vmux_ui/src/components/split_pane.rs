use crate::cn::cn;
use crate::i18n::{CharacterDirection, CurrentLocale, Locale, translate};
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SplitDirection {
    #[default]
    Horizontal,
    Vertical,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SplitClamp {
    pub ratio: f32,
    pub min_ratio: f32,
    pub max_ratio: f32,
}

impl From<SplitClamp> for f32 {
    fn from(clamp: SplitClamp) -> Self {
        let min = if clamp.min_ratio.is_finite() {
            clamp.min_ratio.clamp(0.05, 0.95)
        } else {
            0.15
        };
        let max = if clamp.max_ratio.is_finite() {
            clamp.max_ratio.clamp(min, 0.95)
        } else {
            0.85_f32.max(min)
        };
        if clamp.ratio.is_finite() {
            clamp.ratio.clamp(min, max)
        } else {
            0.5_f32.clamp(min, max)
        }
    }
}

#[component]
pub fn SplitPane(
    ratio: f32,
    first: Element,
    second: Element,
    #[props(default)] direction: SplitDirection,
    #[props(default = 0.15)] min_ratio: f32,
    #[props(default = 0.85)] max_ratio: f32,
    #[props(default = 0.05)] step: f32,
    #[props(default)] on_ratio_change: Option<EventHandler<f32>>,
    #[props(default)] on_reset: Option<EventHandler<()>>,
    #[props(default)] class: String,
) -> Element {
    let clamped = f32::from(SplitClamp {
        ratio,
        min_ratio,
        max_ratio,
    });
    let first_pct = clamped * 100.0;
    let second_pct = (1.0 - clamped) * 100.0;
    let is_horizontal = direction == SplitDirection::Horizontal;

    let container_class = if is_horizontal {
        "flex h-full w-full flex-row overflow-hidden"
    } else {
        "flex h-full w-full flex-col overflow-hidden"
    };
    let handle_class = if is_horizontal {
        "w-1.5 shrink-0 cursor-col-resize bg-border transition-colors hover:bg-primary/60 focus-visible:bg-primary"
    } else {
        "h-1.5 shrink-0 cursor-row-resize bg-border transition-colors hover:bg-primary/60 focus-visible:bg-primary"
    };

    rsx! {
        div {
            "data-vmux-split-pane": if is_horizontal { "horizontal" } else { "vertical" },
            class: cn([container_class, class.as_str()]),
            div {
                class: "min-h-0 min-w-0 overflow-hidden",
                style: "flex-basis: {first_pct:.2}%;",
                {first}
            }
            div {
                role: "separator",
                tabindex: "0",
                aria_label: translate("split-pane-resize"),
                aria_orientation: if is_horizontal { "vertical" } else { "horizontal" },
                aria_valuenow: "{first_pct.round() as i32}",
                class: handle_class,
                ondoubleclick: move |_| {
                    if let Some(handler) = on_reset {
                        handler.call(());
                    }
                },
                onkeydown: move |event: KeyboardEvent| {
                    let Some(handler) = on_ratio_change else {
                        return;
                    };
                    let is_rtl = CharacterDirection::from(&Locale::from(CurrentLocale))
                        == unic_langid::CharacterDirection::RTL;
                    let delta = match (is_horizontal, event.key()) {
                        (true, Key::ArrowLeft) => if is_rtl { step } else { -step },
                        (true, Key::ArrowRight) => if is_rtl { -step } else { step },
                        (false, Key::ArrowUp) => -step,
                        (false, Key::ArrowDown) => step,
                        _ => return,
                    };
                    event.prevent_default();
                    let next = f32::from(SplitClamp {
                        ratio: clamped + delta,
                        min_ratio,
                        max_ratio,
                    });
                    handler.call(next);
                },
            }
            div {
                class: "min-h-0 min-w-0 overflow-hidden",
                style: "flex-basis: {second_pct:.2}%;",
                {second}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_clamp_enforces_bounds_and_handles_non_finite_values() {
        assert_eq!(
            f32::from(SplitClamp {
                ratio: 0.99,
                min_ratio: 0.2,
                max_ratio: 0.8,
            }),
            0.8
        );
        assert_eq!(
            f32::from(SplitClamp {
                ratio: f32::NAN,
                min_ratio: 0.2,
                max_ratio: 0.8,
            }),
            0.5
        );
    }
}
