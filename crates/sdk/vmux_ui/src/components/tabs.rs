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
    rsx! {
        div {
            role: "tablist",
            aria_label: translate("tabs-list-label"),
            "data-vmux-tabs": "",
            class: cn(["flex min-w-0 items-center gap-1 overflow-x-auto border-b border-border/70 px-2 py-1", class.as_str()]),
            for tab in tabs {
                {
                    let is_active = tab.id == active_id;
                    let activate_id = tab.id.clone();
                    let close_id = tab.id.clone();
                    rsx! {
                        div {
                            key: "tab-{tab.id}",
                            role: "tab",
                            aria_selected: is_active,
                            class: if is_active {
                                "inline-flex h-7 shrink-0 select-none items-center gap-1.5 rounded-md bg-card px-2.5 text-ui-xs font-medium text-foreground shadow-[0_1px_2px_rgba(0,0,0,0.05)] ring-1 ring-border/75 transition-[background-color,color,box-shadow] duration-150 ease-out"
                            } else {
                                "inline-flex h-7 shrink-0 select-none items-center gap-1.5 rounded-md px-2.5 text-ui-xs text-muted-foreground transition-[background-color,color] duration-150 ease-out hover:bg-foreground/[0.05] hover:text-foreground"
                            },
                            button {
                                r#type: "button",
                                class: "inline-flex cursor-pointer items-center gap-1.5 truncate",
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
                                    class: "ml-0.5 inline-flex size-4 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-foreground/[0.08] hover:text-foreground",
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
