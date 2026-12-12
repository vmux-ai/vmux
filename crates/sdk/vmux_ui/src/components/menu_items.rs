use crate::cn::cn;
use crate::components::floating::FloatingCollision;
use crate::components::motion::use_presence;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

#[component]
pub fn MenuCheckboxItem(
    label: String,
    checked: bool,
    on_checked_change: EventHandler<bool>,
    #[props(default)] shortcut: Option<String>,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
) -> Element {
    let tone = if disabled {
        "cursor-not-allowed text-muted-foreground/45"
    } else {
        "text-foreground-secondary hover:bg-surface-hover hover:text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            role: "menuitemcheckbox",
            disabled,
            aria_checked: checked,
            "data-state": if checked { "checked" } else { "unchecked" },
            class: cn([
                "flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-left text-[11px] transition-colors focus:outline-none focus-visible:bg-surface-hover focus-visible:text-foreground",
                tone,
                class.as_str(),
            ]),
            onclick: move |_| {
                if !disabled {
                    on_checked_change.call(!checked);
                }
            },
            span { class: "inline-flex size-3.5 shrink-0 items-center justify-center",
                if checked {
                    LineIconView { icon: LineIcon::Check, class: "size-3 text-primary".to_string() }
                }
            }
            span { class: "min-w-0 flex-1 truncate", "{label}" }
            if let Some(shortcut) = shortcut {
                span { class: "shrink-0 font-mono text-[10px] text-muted-foreground", "{shortcut}" }
            }
        }
    }
}

#[component]
pub fn MenuRadioItem(
    label: String,
    checked: bool,
    on_select: EventHandler<()>,
    #[props(default)] shortcut: Option<String>,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
) -> Element {
    let tone = if disabled {
        "cursor-not-allowed text-muted-foreground/45"
    } else {
        "text-foreground-secondary hover:bg-surface-hover hover:text-foreground"
    };
    rsx! {
        button {
            r#type: "button",
            role: "menuitemradio",
            disabled,
            aria_checked: checked,
            "data-state": if checked { "checked" } else { "unchecked" },
            class: cn([
                "flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-left text-[11px] transition-colors focus:outline-none focus-visible:bg-surface-hover focus-visible:text-foreground",
                tone,
                class.as_str(),
            ]),
            onclick: move |_| {
                if !disabled {
                    on_select.call(());
                }
            },
            span { class: "inline-flex size-3.5 shrink-0 items-center justify-center",
                if checked {
                    span { class: "size-1.5 rounded-full bg-primary" }
                }
            }
            span { class: "min-w-0 flex-1 truncate", "{label}" }
            if let Some(shortcut) = shortcut {
                span { class: "shrink-0 font-mono text-[10px] text-muted-foreground", "{shortcut}" }
            }
        }
    }
}

#[component]
pub fn MenuSubmenu(
    label: String,
    #[props(default)] icon: Option<LineIcon>,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
    children: Element,
) -> Element {
    let mut open = use_signal(|| false);
    let submenu_id = use_hook(|| format!("vmux-submenu-{}", dioxus::core::current_scope_id().0));
    let mount_id = submenu_id.clone();
    let presence = use_presence(open(), 120);
    rsx! {
        div {
            class: cn(["relative", class.as_str()]),
            onpointerenter: move |_| {
                if !disabled {
                    open.set(true);
                }
            },
            onpointerleave: move |_| open.set(false),
            onkeydown: move |event: KeyboardEvent| {
                if disabled {
                    return;
                }
                match event.key() {
                    Key::ArrowRight | Key::Enter => {
                        event.prevent_default();
                        open.set(true);
                    }
                    Key::ArrowLeft | Key::Escape => {
                        event.prevent_default();
                        open.set(false);
                    }
                    _ => {}
                }
            },
            button {
                r#type: "button",
                role: "menuitem",
                disabled,
                aria_haspopup: "menu",
                aria_expanded: open(),
                class: "flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-start text-[11px] text-foreground-secondary transition-colors hover:bg-surface-hover hover:text-foreground focus:outline-none focus-visible:bg-surface-hover focus-visible:text-foreground disabled:cursor-not-allowed disabled:opacity-45",
                onclick: move |_| {
                    if !disabled {
                        open.set(!open());
                    }
                },
                if let Some(icon) = icon {
                    LineIconView { icon, class: "size-3.5 shrink-0".to_string() }
                }
                span { class: "min-w-0 flex-1 truncate", "{label}" }
                LineIconView { icon: LineIcon::ChevronRight, class: "size-3 shrink-0 text-muted-foreground rtl:rotate-180".to_string() }
            }
            if presence.mounted {
                div {
                    id: submenu_id,
                    role: "menu",
                    "data-slot": "menu-submenu",
                    "data-state": presence.state,
                    onmounted: move |_| FloatingCollision::new(mount_id.clone()).adjust(),
                    class: "absolute start-full top-0 z-[95] ms-1 min-w-40 rounded-xl border border-border bg-popover p-1 shadow-[var(--shadow-popover)] data-[state=open]:animate-[vmux-popup-in_140ms_var(--ease-out)_forwards] data-[state=closed]:pointer-events-none data-[state=closed]:animate-[vmux-popup-out_120ms_ease-in_forwards] motion-reduce:animate-none",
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
    fn MenuItemsDemo() -> Element {
        rsx! {
            MenuCheckboxItem { label: "Word wrap".to_string(), checked: true, on_checked_change: move |_| {} }
            MenuRadioItem { label: "Dark".to_string(), checked: true, on_select: move |_| {} }
            MenuSubmenu { label: "More".to_string(), "Sub" }
        }
    }

    #[test]
    fn menu_checkbox_radio_and_submenu_render_aria_roles() {
        let mut dom = VirtualDom::new(MenuItemsDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"menuitemcheckbox\""), "{html}");
        assert!(html.contains("role=\"menuitemradio\""), "{html}");
        assert!(html.contains("aria-haspopup=\"menu\""), "{html}");
    }
}
