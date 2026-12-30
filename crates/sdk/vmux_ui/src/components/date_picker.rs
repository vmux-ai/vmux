use std::fmt;

use crate::cn::cn;
use crate::components::floating::FloatingCollision;
use crate::components::motion::use_presence;
use crate::components::popup::use_dismissal;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use crate::transport::{DismissWatch, HostEffect};
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct DateValue {
    pub year: i32,
    pub month: u8,
    pub day: u8,
}

impl fmt::Display for DateValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }
}

#[component]
pub fn DatePicker(
    value: Option<DateValue>,
    on_change: EventHandler<Option<DateValue>>,
    #[props(default)] min_date: Option<DateValue>,
    #[props(default)] max_date: Option<DateValue>,
    #[props(default)] placeholder: String,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
) -> Element {
    let initial = value.unwrap_or(DateValue {
        year: 2026,
        month: 12,
        day: 12,
    });
    let root_id = use_hook(|| format!("vmux-date-picker-{}", dioxus::core::current_scope_id().0));
    let mut open = use_signal(|| false);
    let mut view_year = use_signal(|| initial.year);
    let mut view_month = use_signal(|| initial.month.clamp(1, 12));
    let popover_id = use_hook(|| format!("vmux-datepicker-{}", dioxus::core::current_scope_id().0));
    let mount_id = popover_id.clone();
    use_effect(use_reactive!(|value| {
        if let Some(date) = value {
            view_year.set(date.year);
            view_month.set(date.month.clamp(1, 12));
        }
    }));
    use_effect(use_reactive!(|disabled| {
        if disabled {
            open.set(false);
        }
    }));
    let presence = use_presence(open() && !disabled, 140);

    use_dismissal(
        open() && !disabled,
        EventHandler::new(move |()| open.set(false)),
    );

    let current_year = view_year();
    let current_month = view_month();
    let leading_blanks = {
        let mut y = current_year;
        let m = i32::from(current_month.clamp(1, 12));
        if m < 3 {
            y -= 1;
        }
        let offsets = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
        let w = (y + y / 4 - y / 100 + y / 400 + offsets[(m - 1) as usize] + 1).rem_euclid(7);
        usize::from(w as u8)
    };
    let is_leap = (current_year % 4 == 0 && current_year % 100 != 0) || (current_year % 400 == 0);
    let total_days: u8 = match current_month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        2 if is_leap => 29,
        2 => 28,
        _ => 30,
    };
    let month_label = match current_month {
        1 => "Jan",
        2 => "Feb",
        3 => "Mar",
        4 => "Apr",
        5 => "May",
        6 => "Jun",
        7 => "Jul",
        8 => "Aug",
        9 => "Sep",
        10 => "Oct",
        11 => "Nov",
        _ => "Dec",
    };
    let step_month = move |delta: i32| {
        let total = i64::from(current_year) * 12 + i64::from(current_month.clamp(1, 12)) - 1
            + i64::from(delta);
        let year = total
            .div_euclid(12)
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32;
        (year, (total.rem_euclid(12) + 1) as u8)
    };
    let display = value.map(|date| date.to_string()).unwrap_or_else(|| {
        if placeholder.is_empty() {
            translate("common-select")
        } else {
            placeholder
        }
    });

    rsx! {
        div {
            id: "{root_id}",
            "data-slot": "date-picker",
            "data-state": presence.state,
            class: cn(["relative inline-flex", class.as_str()]),
            onkeydown: move |event: KeyboardEvent| {
                if open() && event.key() == Key::Escape {
                    event.prevent_default();
                    open.set(false);
                }
            },
            if open() && !disabled {
                DatePickerOutsideDismiss {
                    root_id: root_id.clone(),
                    ondismiss: move |()| open.set(false),
                }
            }
            button {
                r#type: "button",
                disabled,
                aria_expanded: open(),
                aria_haspopup: "dialog",
                class: "inline-flex h-8 min-w-40 cursor-pointer items-center justify-between gap-2 rounded-lg border border-control-border bg-control-bg px-3 text-ui font-mono tabular-nums text-foreground shadow-xs transition-colors hover:border-control-border-hover hover:bg-control-bg-hover focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-45",
                onclick: move |event: MouseEvent| {
                    event.stop_propagation();
                    if !disabled {
                        open.set(!open());
                    }
                },
                span { class: if value.is_some() { "text-foreground" } else { "text-muted-foreground" }, "{display}" }
                LineIconView { icon: LineIcon::ChevronDown, class: "size-3.5 text-muted-foreground".to_string() }
            }
            if presence.mounted {
                div {
                    id: popover_id,
                    role: "dialog",
                    "data-slot": "date-picker-popover",
                    "data-state": presence.state,
                    onmounted: move |_| {
                        let _ = bool::from(HostEffect::from(FloatingCollision::from(
                            mount_id.clone(),
                        )));
                    },
                    onclick: move |event: MouseEvent| event.stop_propagation(),
                    class: "absolute start-0 top-full z-[90] mt-2 w-64 rounded-xl border border-border bg-popover p-3 text-foreground shadow-[var(--shadow-popover)] data-[state=open]:animate-[vmux-popup-in_160ms_var(--ease-out)_forwards] data-[state=closed]:pointer-events-none data-[state=closed]:animate-[vmux-popup-out_140ms_ease-in_forwards] motion-reduce:animate-none",
                    div { class: "mb-2 flex items-center justify-between gap-2",
                        button {
                            r#type: "button",
                            disabled,
                            aria_label: translate("common-decrease"),
                            class: "inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-surface-hover hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-45",
                            onclick: move |_| {
                                if !disabled {
                                    let (y, m) = step_month(-1);
                                    view_year.set(y);
                                    view_month.set(m);
                                }
                            },
                            LineIconView { icon: LineIcon::ChevronLeft, class: "size-3.5 rtl:rotate-180".to_string() }
                        }
                        span { class: "text-ui-sm font-semibold tabular-nums", "{month_label} {current_year}" }
                        button {
                            r#type: "button",
                            disabled,
                            aria_label: translate("common-increase"),
                            class: "inline-flex size-7 cursor-pointer items-center justify-center rounded-md text-muted-foreground hover:bg-surface-hover hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-45",
                            onclick: move |_| {
                                if !disabled {
                                    let (y, m) = step_month(1);
                                    view_year.set(y);
                                    view_month.set(m);
                                }
                            },
                            LineIconView { icon: LineIcon::ChevronRight, class: "size-3.5 rtl:rotate-180".to_string() }
                        }
                    }
                    div { class: "mb-1 grid grid-cols-7 text-center font-mono text-[10px] text-muted-foreground",
                        for wd in ["Su", "Mo", "Tu", "We", "Th", "Fr", "Sa"] {
                            span { key: "wd-{wd}", "{wd}" }
                        }
                    }
                    div { role: "grid", class: "grid grid-cols-7 gap-0.5",
                        for blank in 0..leading_blanks {
                            span { key: "blank-{blank}", class: "size-8" }
                        }
                        for day in 1..=total_days {
                            {
                                let candidate = DateValue {
                                    year: current_year,
                                    month: current_month,
                                    day,
                                };
                                let is_selected = value == Some(candidate);
                                let out_of_bounds = min_date.is_some_and(|min| candidate < min)
                                    || max_date.is_some_and(|max| candidate > max);
                                let day_class = if is_selected {
                                    "inline-flex size-8 cursor-pointer items-center justify-center rounded-md bg-primary font-mono text-ui-xs font-semibold tabular-nums text-primary-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45"
                                } else {
                                    "inline-flex size-8 cursor-pointer items-center justify-center rounded-md font-mono text-ui-xs tabular-nums text-foreground transition-colors hover:bg-surface-hover focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 disabled:cursor-not-allowed disabled:opacity-35"
                                };
                                rsx! {
                                    button {
                                        key: "day-{day}",
                                        r#type: "button",
                                        role: "gridcell",
                                        disabled: disabled || out_of_bounds,
                                        aria_selected: is_selected,
                                        class: day_class,
                                        onclick: move |_| {
                                            if !disabled && !out_of_bounds {
                                                on_change.call(Some(candidate));
                                                open.set(false);
                                            }
                                        },
                                        "{day}"
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn DatePickerOutsideDismiss(root_id: String, ondismiss: EventHandler<()>) -> Element {
    use_future(move || {
        let root_id = root_id.clone();
        async move {
            if (DismissWatch::Outside {
                element: root_id,
                open_attribute: None,
            })
            .await
            {
                ondismiss.call(());
            }
        }
    });
    rsx! {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn DatePickerDemo() -> Element {
        rsx! {
            DatePicker {
                value: Some(DateValue {
                    year: 2026,
                    month: 12,
                    day: 12,
                }),
                on_change: move |_| {},
            }
        }
    }

    #[test]
    fn date_picker_formats_selected_date_in_trigger() {
        let mut dom = VirtualDom::new(DatePickerDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("2026-12-12"), "{html}");
        assert!(html.contains("aria-haspopup=\"dialog\""), "{html}");
    }
}
