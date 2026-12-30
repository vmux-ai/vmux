use crate::cn::cn;
use crate::components::floating::FloatingCollision;
use crate::components::motion::use_presence;
use crate::platform::Platform;
use crate::transport::HostEffect;
use dioxus::core::Task;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HoverCardPlacement {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

#[component]
pub fn HoverCard(
    #[props(default)] placement: HoverCardPlacement,
    #[props(default = 220)] open_delay_ms: u32,
    #[props(default = 160)] close_delay_ms: u32,
    #[props(default)] class: String,
    #[props(default)] content_class: String,
    trigger: Element,
    children: Element,
) -> Element {
    let mut open = use_signal(|| false);
    let mut timer = use_signal(|| None::<Task>);
    let content_id = use_hook(|| format!("vmux-hover-card-{}", dioxus::core::current_scope_id().0));
    let mount_id = content_id.clone();
    let presence = use_presence(open(), 140);

    use_drop(move || {
        if let Some(task) = timer.write().take() {
            task.cancel();
        }
    });

    rsx! {
        span {
            "data-slot": "hover-card",
            "data-state": presence.state,
            class: cn(["relative inline-flex", class.as_str()]),
            onpointerenter: move |_| {
                if let Some(task) = timer.write().take() {
                    task.cancel();
                }
                if !open() {
                    timer.set(Some(spawn(async move {
                        Platform::sleep(open_delay_ms).await;
                        open.set(true);
                    })));
                }
            },
            onpointerleave: move |_| {
                if let Some(task) = timer.write().take() {
                    task.cancel();
                }
                if open() {
                    timer.set(Some(spawn(async move {
                        Platform::sleep(close_delay_ms).await;
                        open.set(false);
                    })));
                }
            },
            onfocusin: move |_| {
                if let Some(task) = timer.write().take() {
                    task.cancel();
                }
                open.set(true);
            },
            onfocusout: move |_| {
                if let Some(task) = timer.write().take() {
                    task.cancel();
                }
                open.set(false);
            },
            onkeydown: move |event: KeyboardEvent| {
                if open() && event.key() == Key::Escape {
                    if let Some(task) = timer.write().take() {
                        task.cancel();
                    }
                    event.prevent_default();
                    open.set(false);
                }
            },
            {trigger}
            if presence.mounted {
                div {
                    id: content_id,
                    "data-slot": "hover-card-content",
                    "data-state": presence.state,
                    onmounted: move |_| {
                        let _ = bool::from(HostEffect::from(FloatingCollision::from(
                            mount_id.clone(),
                        )));
                    },
                    class: cn([
                        "absolute z-[90] w-64 rounded-xl border border-border bg-popover p-3.5 text-start text-ui-xs text-foreground shadow-[var(--shadow-popover)] data-[state=open]:animate-[vmux-popup-in_160ms_var(--ease-out)_forwards] data-[state=closed]:pointer-events-none data-[state=closed]:animate-[vmux-popup-out_140ms_ease-in_forwards] motion-reduce:animate-none",
                        match placement {
                            HoverCardPlacement::Top => "bottom-full left-1/2 mb-2 -translate-x-1/2",
                            HoverCardPlacement::Bottom => "top-full left-1/2 mt-2 -translate-x-1/2",
                            HoverCardPlacement::Left => "right-full top-1/2 mr-2 -translate-y-1/2",
                            HoverCardPlacement::Right => "left-full top-1/2 ml-2 -translate-y-1/2",
                        },
                        content_class.as_str(),
                    ]),
                    {children}
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn HoverCardDemo() -> Element {
        rsx! {
            HoverCard {
                trigger: rsx! { span { "@vmux" } },
                "Preview card"
            }
        }
    }

    #[test]
    fn hover_card_renders_trigger_closed_by_default() {
        let mut dom = VirtualDom::new(HoverCardDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("@vmux"), "{html}");
        assert!(!html.contains("Preview card"), "{html}");
    }
}
