use crate::cn::cn;
use crate::components::floating::FloatingCollision;
use crate::components::motion::use_presence;
use crate::i18n::{CharacterDirection, CurrentLocale, Locale};
use crate::icon::{LineIcon, LineIconView};
use crate::transport::{DismissWatch, HostEffect};
use dioxus::core::{Task, current_scope_id};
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
                "flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-start text-[11px] transition-colors focus:outline-none focus-visible:bg-surface-hover focus-visible:text-foreground",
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
                "flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-start text-[11px] transition-colors focus:outline-none focus-visible:bg-surface-hover focus-visible:text-foreground",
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
    let scope_id = use_hook(|| current_scope_id().0);
    let root_id = format!("vmux-submenu-root-{scope_id}");
    let submenu_id = format!("vmux-submenu-{scope_id}");
    let mount_id = submenu_id.clone();
    let mut open = use_signal(|| false);
    let mut close_task = use_signal(|| None::<Task>);
    use_drop(move || {
        if let Some(task) = close_task.write().take() {
            task.cancel();
        }
    });
    let presence = use_presence(open() && !disabled, 120);
    rsx! {
        div {
            id: "{root_id}",
            class: cn(["relative", class.as_str()]),
            onpointerenter: move |_| {
                if let Some(task) = close_task.write().take() {
                    task.cancel();
                }
                if !disabled {
                    open.set(true);
                }
            },
            onpointerleave: move |_| {
                if let Some(task) = close_task.write().take() {
                    task.cancel();
                }
                close_task.set(Some(spawn(async move {
                    crate::platform::Platform::Sleep(120).await;
                    open.set(false);
                })));
            },
            onkeydown: move |event: KeyboardEvent| {
                if disabled || !open() {
                    return;
                }
                let is_rtl = CharacterDirection::from(&Locale::from(CurrentLocale))
                    == unic_langid::CharacterDirection::RTL;
                let close_key = if is_rtl {
                    Key::ArrowRight
                } else {
                    Key::ArrowLeft
                };
                if event.key() == close_key || event.key() == Key::Escape {
                    event.prevent_default();
                    event.stop_propagation();
                    open.set(false);
                }
            },
            if open() && !disabled {
                MenuSubmenuOutsideDismiss {
                    root_id: root_id.clone(),
                    ondismiss: move |()| open.set(false),
                }
            }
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
                onkeydown: move |event: KeyboardEvent| {
                    if disabled {
                        return;
                    }
                    let is_rtl = CharacterDirection::from(&Locale::from(CurrentLocale))
                        == unic_langid::CharacterDirection::RTL;
                    let open_key = if is_rtl {
                        Key::ArrowLeft
                    } else {
                        Key::ArrowRight
                    };
                    if event.key() == open_key || event.key() == Key::Enter {
                        event.prevent_default();
                        event.stop_propagation();
                        open.set(true);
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
                    class: "absolute start-full top-0 z-[95] ps-1",
                    div {
                        id: submenu_id,
                        role: "menu",
                        "data-slot": "menu-submenu",
                        "data-state": presence.state,
                        onmounted: move |_| {
                            let _ = bool::from(HostEffect::from(FloatingCollision::from(
                                mount_id.clone(),
                            )));
                        },
                        class: "min-w-40 rounded-xl border border-border bg-popover p-1 shadow-[var(--shadow-popover)] data-[state=open]:animate-[vmux-popup-in_140ms_var(--ease-out)_forwards] data-[state=closed]:pointer-events-none data-[state=closed]:animate-[vmux-popup-out_120ms_ease-in_forwards] motion-reduce:animate-none",
                        {children}
                    }
                }
            }
        }
    }
}

#[component]
fn MenuSubmenuOutsideDismiss(root_id: String, ondismiss: EventHandler<()>) -> Element {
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
