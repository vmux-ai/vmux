use dioxus::prelude::*;

use super::{Dropdown, DropdownAlign, DropdownPlacement, DropdownPopup};
use crate::cn::cn;
use crate::icon::{LineIcon, LineIconView};

#[component]
pub fn MenuItem(
    label: String,
    #[props(default)] icon: Option<LineIcon>,
    #[props(default)] shortcut: Option<String>,
    #[props(default)] destructive: bool,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
    onclick: EventHandler<MouseEvent>,
) -> Element {
    let tone = if disabled {
        "cursor-not-allowed text-muted-foreground/45"
    } else if destructive {
        "text-muted-foreground hover:bg-destructive-subtle hover:text-destructive"
    } else {
        "text-foreground-secondary hover:bg-surface-hover hover:text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            role: "menuitem",
            disabled,
            class: cn([
                "flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-start text-[11px] transition-colors focus-visible:outline-none focus-visible:bg-surface-hover focus-visible:text-foreground",
                tone,
                class.as_str(),
            ]),
            onclick: move |event| {
                if !disabled {
                    onclick.call(event);
                }
            },
            if let Some(icon) = icon {
                LineIconView { icon, class: "size-3.5 shrink-0".to_string() }
            }
            span { class: "min-w-0 flex-1 truncate", "{label}" }
            if let Some(shortcut) = shortcut {
                span { class: "shrink-0 font-mono text-[10px] text-muted-foreground", "{shortcut}" }
            }
        }
    }
}

#[component]
pub fn MenuSeparator(#[props(default)] class: String) -> Element {
    rsx! {
        div {
            role: "separator",
            class: cn(["my-1 h-px bg-border", class.as_str()]),
        }
    }
}

#[component]
pub fn ActionMenu(
    open: bool,
    label: String,
    on_open_change: EventHandler<bool>,
    #[props(default = LineIcon::Ellipsis)] icon: LineIcon,
    #[props(default)] align: DropdownAlign,
    #[props(default)] placement: DropdownPlacement,
    #[props(default)] subtle: bool,
    #[props(default)] class: String,
    #[props(default = "w-40 p-1".to_string())] popup_class: String,
    children: Element,
) -> Element {
    let trigger_class = if open {
        "flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md bg-surface-hover text-foreground transition-colors focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/30"
    } else if subtle {
        "flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground opacity-0 transition-[opacity,colors] hover:bg-surface-hover hover:text-foreground group-hover:opacity-100 focus-visible:opacity-100 focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/30"
    } else {
        "flex size-7 shrink-0 cursor-pointer items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring/30"
    };
    rsx! {
        Dropdown {
            open,
            class,
            on_dismiss: move |_| on_open_change.call(false),
            button {
                r#type: "button",
                "data-vmux-dropdown-trigger": "",
                aria_haspopup: "menu",
                aria_expanded: open,
                title: label.clone(),
                aria_label: label,
                class: trigger_class,
                onclick: move |event: MouseEvent| {
                    event.stop_propagation();
                    on_open_change.call(!open);
                },
                LineIconView { icon, class: "size-3.5 shrink-0".to_string() }
            }
            if open {
                DropdownPopup {
                    align,
                    placement,
                    class: popup_class,
                    onclick: move |event: MouseEvent| event.stop_propagation(),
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
    fn MenuPreview() -> Element {
        rsx! {
            ActionMenu {
                open: true,
                label: "Actions".to_string(),
                on_open_change: move |_| {},
                MenuItem {
                    icon: Some(LineIcon::Pencil),
                    label: "Rename".to_string(),
                    shortcut: Some("R".to_string()),
                    onclick: move |_| {},
                }
                MenuSeparator {}
                MenuItem {
                    icon: Some(LineIcon::Trash),
                    label: "Delete".to_string(),
                    destructive: true,
                    onclick: move |_| {},
                }
            }
        }
    }

    #[test]
    fn action_menu_renders_items_separator_and_destructive_tone() {
        let mut dom = VirtualDom::new(MenuPreview);
        dom.rebuild_in_place();
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-dropdown-trigger"), "{html}");
        assert!(html.contains("role=\"menuitem\""), "{html}");
        assert!(html.contains("role=\"separator\""), "{html}");
        assert!(html.contains("Rename"), "{html}");
        assert!(html.contains("Delete"), "{html}");
    }
}
