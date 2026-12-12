use crate::cn::cn;
use crate::components::motion::use_presence;
use crate::components::popup::Dismissal;
use dioxus::prelude::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PopoverPlacement {
    Top,
    #[default]
    Bottom,
    Left,
    Right,
}

impl PopoverPlacement {
    fn position_class(self) -> &'static str {
        match self {
            Self::Top => "bottom-full left-1/2 mb-2 -translate-x-1/2",
            Self::Bottom => "top-full left-1/2 mt-2 -translate-x-1/2",
            Self::Left => "right-full top-1/2 mr-2 -translate-y-1/2",
            Self::Right => "left-full top-1/2 ml-2 -translate-y-1/2",
        }
    }
}

#[component]
pub fn Popover(
    open: bool,
    on_open_change: EventHandler<bool>,
    #[props(default)] placement: PopoverPlacement,
    #[props(default)] aria_label: String,
    #[props(default)] class: String,
    #[props(default)] content_class: String,
    trigger: Element,
    children: Element,
) -> Element {
    let presence = use_presence(open, 140);
    Dismissal::use_listener(
        open,
        EventHandler::new(move |()| on_open_change.call(false)),
    );

    rsx! {
        div {
            "data-slot": "popover",
            "data-state": presence.state,
            class: cn(["relative inline-flex", class.as_str()]),
            onkeydown: move |event: KeyboardEvent| {
                if open && event.key() == Key::Escape {
                    event.prevent_default();
                    on_open_change.call(false);
                }
            },
            div {
                aria_expanded: open,
                aria_haspopup: "dialog",
                onclick: move |event: MouseEvent| {
                    event.stop_propagation();
                    on_open_change.call(!open);
                },
                {trigger}
            }
            if presence.mounted {
                div {
                    role: "dialog",
                    aria_label: (!aria_label.is_empty()).then_some(aria_label),
                    "data-slot": "popover-content",
                    "data-state": presence.state,
                    onclick: move |event: MouseEvent| event.stop_propagation(),
                    class: cn([
                        "absolute z-[90] min-w-56 rounded-xl border border-border bg-popover p-3.5 text-ui-sm text-foreground shadow-[var(--shadow-popover)] data-[state=open]:animate-[vmux-popup-in_160ms_var(--ease-out)_forwards] data-[state=closed]:pointer-events-none data-[state=closed]:animate-[vmux-popup-out_140ms_ease-in_forwards] motion-reduce:animate-none",
                        placement.position_class(),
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
    fn PopoverDemo() -> Element {
        rsx! {
            Popover {
                open: true,
                placement: PopoverPlacement::Top,
                aria_label: "Display settings".to_string(),
                on_open_change: move |_| {},
                trigger: rsx! { button { r#type: "button", "Configure" } },
                "Popover body"
            }
        }
    }

    #[test]
    fn popover_renders_open_dialog_with_placement_and_trigger_aria() {
        let mut dom = VirtualDom::new(PopoverDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("aria-expanded=true"), "{html}");
        assert!(html.contains("aria-haspopup=\"dialog\""), "{html}");
        assert!(html.contains("role=\"dialog\""), "{html}");
        assert!(html.contains("Popover body"), "{html}");
        assert!(html.contains("bottom-full"), "{html}");
    }
}
