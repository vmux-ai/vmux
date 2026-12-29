use crate::cn::cn;
use crate::components::popup::Dismissal;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TooltipPlacement {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

#[component]
pub fn Tooltip(
    label: String,
    #[props(default)] placement: TooltipPlacement,
    children: Element,
) -> Element {
    let mut dismissed = use_signal(|| false);
    let mut active = use_signal(|| false);
    Dismissal::use_listener(
        active(),
        EventHandler::new(move |()| {
            dismissed.set(true);
            active.set(false);
        }),
    );
    let (position_class, hover_class) = match placement {
        TooltipPlacement::Top => (
            "bottom-full left-1/2 mb-2 -translate-x-1/2 -translate-y-1",
            "group-hover/tooltip:translate-y-0 group-focus-within/tooltip:translate-y-0",
        ),
        TooltipPlacement::Bottom => (
            "top-full left-1/2 mt-2 -translate-x-1/2 translate-y-1",
            "group-hover/tooltip:translate-y-0 group-focus-within/tooltip:translate-y-0",
        ),
        TooltipPlacement::Left => (
            "right-full top-1/2 mr-2 -translate-x-1 -translate-y-1/2",
            "group-hover/tooltip:translate-x-0 group-focus-within/tooltip:translate-x-0",
        ),
        TooltipPlacement::Right => (
            "left-full top-1/2 ml-2 translate-x-1 -translate-y-1/2",
            "group-hover/tooltip:translate-x-0 group-focus-within/tooltip:translate-x-0",
        ),
    };
    let bubble_class = cn([
        "pointer-events-none absolute z-[100] scale-[0.97] whitespace-nowrap rounded-md bg-foreground px-2 py-1 text-ui-xs font-medium text-background opacity-0 shadow-lg ring-1 ring-inset ring-white/10 transition-[opacity,transform] delay-250 duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] group-hover/tooltip:scale-100 group-hover/tooltip:opacity-100 group-focus-within/tooltip:scale-100 group-focus-within/tooltip:opacity-100 motion-reduce:transition-none",
        position_class,
        hover_class,
    ]);
    rsx! {
        span {
            class: "group/tooltip relative inline-flex",
            onpointerenter: move |_| {
                dismissed.set(false);
                active.set(true);
            },
            onpointerleave: move |_| active.set(false),
            onfocusin: move |_| {
                dismissed.set(false);
                active.set(true);
            },
            onfocusout: move |_| active.set(false),
            onpointerdown: move |_| {
                dismissed.set(true);
            },
            {children}
            if !dismissed() {
                span {
                    role: "tooltip",
                    class: "{bubble_class}",
                    "{label}"
                }
            }
        }
    }
}
