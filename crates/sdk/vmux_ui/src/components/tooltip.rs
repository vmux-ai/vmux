use crate::components::popup::Dismissal;
use dioxus::prelude::*;

#[component]
pub fn Tooltip(label: String, children: Element) -> Element {
    let mut dismissed = use_signal(|| false);
    let mut active = use_signal(|| false);
    Dismissal::use_listener(
        active(),
        EventHandler::new(move |()| {
            dismissed.set(true);
            active.set(false);
        }),
    );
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
                    class: "pointer-events-none absolute left-1/2 top-full z-[100] mt-2 -translate-x-1/2 translate-y-1 scale-[0.97] whitespace-nowrap rounded-md bg-foreground px-2 py-1 text-ui-xs font-medium text-background opacity-0 shadow-lg ring-1 ring-inset ring-white/10 transition-[opacity,transform] delay-250 duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] group-hover/tooltip:translate-y-0 group-hover/tooltip:scale-100 group-hover/tooltip:opacity-100 group-focus-within/tooltip:translate-y-0 group-focus-within/tooltip:scale-100 group-focus-within/tooltip:opacity-100 motion-reduce:transition-none",
                    "{label}"
                }
            }
        }
    }
}
