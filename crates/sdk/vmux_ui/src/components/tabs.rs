use std::collections::HashMap;
use std::rc::Rc;

use crate::cn::cn;
use crate::i18n::translate;
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabSpec {
    pub id: String,
    pub label: String,
    pub closable: bool,
    pub dirty: bool,
    pub badge: Option<String>,
}

#[component]
pub fn Tabs(
    tabs: Vec<TabSpec>,
    active_id: String,
    on_activate: EventHandler<String>,
    #[props(default)] on_close: Option<EventHandler<String>>,
    #[props(default)] class: String,
) -> Element {
    let mut list_ref: Signal<Option<Rc<MountedData>>> = use_signal(|| None);
    let mut tab_refs: Signal<HashMap<String, Rc<MountedData>>> = use_signal(HashMap::new);
    let mut indicator: Signal<Option<(f64, f64)>> = use_signal(|| None);
    let mut animate_indicator: Signal<bool> = use_signal(|| false);
    let mut resize_rev: Signal<u64> = use_signal(|| 0);

    let tabs_key: String = tabs
        .iter()
        .map(|tab| tab.id.as_str())
        .collect::<Vec<_>>()
        .join("\0");

    let effect_active_id = active_id.clone();
    use_effect(use_reactive!(|(effect_active_id, tabs_key)| {
        let _ = tabs_key;
        let _ = resize_rev();
        let list = list_ref();
        let target = tab_refs.read().get(&effect_active_id).cloned();
        let Some((list, target)) = list.zip(target) else {
            return;
        };
        let had_previous = indicator.peek().is_some();
        spawn(async move {
            let (Ok(list_rect), Ok(tab_rect)) =
                (list.get_client_rect().await, target.get_client_rect().await)
            else {
                return;
            };
            let left = (tab_rect.origin.x - list_rect.origin.x).max(0.0);
            let width = tab_rect.size.width.max(0.0);
            if width <= 0.0 {
                return;
            }
            animate_indicator.set(had_previous);
            indicator.set(Some((left, width)));
        });
    }));

    let measured = indicator();
    let indicator_class = if animate_indicator() {
        "pointer-events-none absolute inset-y-0 left-0 z-0 rounded-md bg-popover shadow-[0_1px_2px_rgba(0,0,0,0.07)] ring-1 ring-inset ring-border/80 transition-[transform,width] duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none dark:bg-card"
    } else {
        "pointer-events-none absolute inset-y-0 left-0 z-0 rounded-md bg-popover shadow-[0_1px_2px_rgba(0,0,0,0.07)] ring-1 ring-inset ring-border/80 dark:bg-card"
    };

    rsx! {
        div {
            role: "tablist",
            aria_label: translate("tabs-list-label"),
            "data-vmux-tabs": "",
            class: cn(["flex min-w-0 items-center overflow-x-auto border-b border-border/70 px-2 py-1", class.as_str()]),
            onresize: move |_| {
                resize_rev.set(resize_rev().wrapping_add(1));
            },
            div {
                class: "relative inline-flex min-w-full items-center gap-1",
                onmounted: move |event: Event<MountedData>| {
                    list_ref.set(Some(event.data()));
                },
                if let Some((left, width)) = measured {
                    span {
                        "aria-hidden": "true",
                        "data-slot": "tabs-indicator",
                        class: indicator_class,
                        style: "width:{width:.2}px;transform:translateX({left:.2}px);",
                    }
                }
                for tab in tabs {
                    {
                        let is_active = tab.id == active_id;
                        let mount_id = tab.id.clone();
                        let activate_id = tab.id.clone();
                        let close_id = tab.id.clone();
                        let tab_class = if is_active && measured.is_none() {
                            "relative z-10 inline-flex h-7 shrink-0 select-none items-center gap-1.5 rounded-md bg-popover px-2.5 text-ui-xs font-medium text-foreground shadow-[0_1px_2px_rgba(0,0,0,0.07)] ring-1 ring-inset ring-border/80 transition-colors duration-150 ease-out dark:bg-card"
                        } else if is_active {
                            "relative z-10 inline-flex h-7 shrink-0 select-none items-center gap-1.5 rounded-md px-2.5 text-ui-xs font-medium text-foreground transition-colors duration-150 ease-out"
                        } else {
                            "relative z-10 inline-flex h-7 shrink-0 select-none items-center gap-1.5 rounded-md px-2.5 text-ui-xs font-medium text-muted-foreground transition-colors duration-150 ease-out hover:bg-foreground/[0.045] hover:text-foreground"
                        };
                        rsx! {
                            div {
                                key: "tab-{tab.id}",
                                role: "tab",
                                aria_selected: is_active,
                                class: tab_class,
                                onmounted: move |event: Event<MountedData>| {
                                    tab_refs.write().insert(mount_id.clone(), event.data());
                                },
                                button {
                                    r#type: "button",
                                    class: "inline-flex cursor-pointer items-center gap-1.5 truncate rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                                    onclick: move |_| on_activate.call(activate_id.clone()),
                                    if tab.dirty {
                                        span { class: "size-1.5 shrink-0 rounded-full bg-primary" }
                                    }
                                    span { class: "truncate", "{tab.label}" }
                                    if let Some(badge) = &tab.badge {
                                        span { class: "rounded bg-foreground/[0.06] px-1 py-0.5 font-mono text-[10px] text-muted-foreground", "{badge}" }
                                    }
                                }
                                if tab.closable
                                    && let Some(handler) = on_close
                                {
                                    button {
                                        r#type: "button",
                                        aria_label: translate("tabs-close"),
                                        class: "ml-0.5 inline-flex size-4 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-foreground/[0.08] hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                                        onclick: move |_| handler.call(close_id.clone()),
                                        "×"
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

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[component]
    fn TabsDemo() -> Element {
        rsx! {
            Tabs {
                tabs: vec![
                    TabSpec {
                        id: "router".into(),
                        label: "router.rs".into(),
                        closable: true,
                        dirty: true,
                        badge: None,
                    },
                    TabSpec {
                        id: "cache".into(),
                        label: "cache.rs".into(),
                        closable: true,
                        dirty: false,
                        badge: None,
                    },
                ],
                active_id: "cache".to_string(),
                on_activate: move |_| {},
            }
        }
    }

    #[test]
    fn tabs_render_active_and_inactive_aria_selection_states() {
        let mut dom = VirtualDom::new(TabsDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("router.rs"), "{html}");
        assert!(html.contains("cache.rs"), "{html}");
        assert!(html.contains("aria-selected=false"), "{html}");
        assert!(html.contains("aria-selected=true"), "{html}");
    }
}
