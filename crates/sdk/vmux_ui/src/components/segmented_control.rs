use crate::cn::cn;
use crate::icon::{LineIcon, LineIconView};
use crate::transport::{HostBinding, HostEffect};
use dioxus::core::current_scope_id;
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SegmentedControlItem {
    pub id: String,
    pub label: String,
    pub icon: Option<LineIcon>,
}

impl SegmentedControlItem {
    pub fn new(id: impl Into<String>, label: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            icon: None,
        }
    }
}

#[component]
pub fn SegmentedControl(
    active: String,
    items: Vec<SegmentedControlItem>,
    onselect: EventHandler<String>,
    #[props(default)] class: String,
) -> Element {
    let scope_id = use_hook(|| current_scope_id().0);
    let count = items.len();
    let item_ids: Vec<String> = items.iter().map(|item| item.id.clone()).collect();
    let active_index = items.iter().position(|item| item.id == active);
    let thumb_style = active_index
        .filter(|_| count > 0)
        .map(|idx| format!("width:calc((100% - 4px) / {count});--vmux-seg-idx:{idx};"));
    rsx! {
        div {
            class: cn([
                "relative inline-grid h-8 shrink-0 auto-cols-fr grid-flow-col items-center rounded-lg bg-surface-hover p-0.5 ring-1 ring-inset ring-border-subtle",
                class.as_str(),
            ]),
            role: "tablist",
            if let Some(thumb_style) = thumb_style {
                span {
                    "aria-hidden": "true",
                    "data-slot": "segmented-thumb",
                    class: "pointer-events-none absolute top-0.5 bottom-0.5 start-0.5 rounded-md bg-popover shadow-xs ring-1 ring-border [transform:translateX(calc(var(--vmux-seg-idx)*100%))] rtl:[transform:translateX(calc(var(--vmux-seg-idx)*-100%))] transition-transform duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] motion-reduce:transition-none dark:bg-card",
                    style: "{thumb_style}",
                }
            }
            for item in items {
                {
                    let is_active = item.id == active;
                    let seg_id = format!("vmux-seg-{scope_id}-{}", item.id);
                    let click_id = item.id.clone();
                    let key_id = item.id.clone();
                    let nav_ids = item_ids.clone();
                    rsx! {
                        button {
                            key: "{item.id}",
                            id: "{seg_id}",
                            r#type: "button",
                            role: "tab",
                            tabindex: if is_active { "0" } else { "-1" },
                            aria_selected: is_active,
                            class: if is_active {
                                "relative z-10 flex h-7 cursor-pointer select-none items-center justify-center gap-1.5 rounded-md px-2.5 text-ui-xs font-medium text-foreground transition-colors duration-150 ease-out focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 motion-reduce:transition-none"
                            } else {
                                "relative z-10 flex h-7 cursor-pointer select-none items-center justify-center gap-1.5 rounded-md px-2.5 text-ui-xs font-medium text-muted-foreground transition-colors duration-150 ease-out hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45 motion-reduce:transition-none"
                            },
                            onclick: move |_| onselect.call(click_id.clone()),
                            onkeydown: move |event: KeyboardEvent| {
                                if nav_ids.is_empty() {
                                    return;
                                }
                                let Some(pos) = nav_ids.iter().position(|id| id == &key_id) else {
                                    return;
                                };
                                let next_idx = match event.key() {
                                    Key::ArrowRight => Some((pos + 1) % nav_ids.len()),
                                    Key::ArrowLeft => Some(if pos == 0 {
                                        nav_ids.len() - 1
                                    } else {
                                        pos - 1
                                    }),
                                    Key::Home => Some(0),
                                    Key::End => Some(nav_ids.len() - 1),
                                    _ => None,
                                };
                                if let Some(target_idx) = next_idx {
                                    event.prevent_default();
                                    let target = nav_ids[target_idx].clone();
                                    let target_id = format!("vmux-seg-{scope_id}-{target}");
                                    onselect.call(target);
                                    HostBinding::emit_effect(HostEffect::Focus {
                                        element: target_id,
                                    });
                                }
                            },
                            if let Some(icon) = item.icon {
                                LineIconView { icon, class: "size-3.5 shrink-0".to_string() }
                            }
                            "{item.label}"
                        }
                    }
                }
            }
        }
    }
}
