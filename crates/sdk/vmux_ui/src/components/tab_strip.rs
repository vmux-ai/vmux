use crate::cn::cn;
use crate::components::a11y::{RovingOrientation, RovingTabindex};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use crate::transport::HostBinding;
use dioxus::core::current_scope_id;
use dioxus::prelude::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TabStripItem {
    pub id: String,
    pub label: String,
    pub dirty: bool,
    pub pinned: bool,
    pub badge: Option<String>,
    pub closable: bool,
    pub active: bool,
}

impl TabStripItem {
    pub fn resolve_active_id(items: &[Self], active_id: Option<&str>) -> Option<String> {
        if let Some(id) = active_id
            && items.iter().any(|item| item.id == id)
        {
            return Some(id.to_string());
        }
        items
            .iter()
            .find(|item| item.active)
            .or_else(|| items.first())
            .map(|item| item.id.clone())
    }

    pub fn reorder_target(len: usize, from: usize, delta: isize) -> Option<usize> {
        if from >= len || len < 2 {
            return None;
        }
        let next = from as isize + delta;
        if next < 0 || next as usize >= len {
            return None;
        }
        Some(next as usize)
    }
}

#[component]
pub fn TabStrip(
    items: Vec<TabStripItem>,
    #[props(default)] active_id: Option<String>,
    on_select: EventHandler<String>,
    #[props(default)] on_close: Option<EventHandler<String>>,
    #[props(default)] on_reorder: Option<EventHandler<(usize, usize)>>,
    #[props(default)] aria_label: String,
    #[props(default)] trailing: Option<Element>,
    #[props(default)] class: String,
) -> Element {
    let scope_id = use_hook(|| current_scope_id().0);
    let dragged_index = use_signal(|| None::<usize>);
    let resolved_label = if aria_label.is_empty() {
        translate("tabs-list-label")
    } else {
        aria_label
    };
    let current_active = TabStripItem::resolve_active_id(&items, active_id.as_deref());
    let tab_ids: Vec<String> = items.iter().map(|item| item.id.clone()).collect();

    rsx! {
        div {
            role: "tablist",
            aria_label: "{resolved_label}",
            aria_orientation: "horizontal",
            "data-vmux-tab-strip": "",
            class: cn([
                "flex min-w-0 items-center gap-1 overflow-x-auto border-b border-border-subtle bg-card/70 px-2 py-1",
                class.as_str(),
            ]),
            for (index, item) in items.into_iter().enumerate() {
                TabStripTab {
                    key: "tab-strip-{item.id}",
                    scope_id,
                    index,
                    is_active: current_active.as_deref() == Some(item.id.as_str()),
                    item,
                    tab_ids: tab_ids.clone(),
                    dragged_index,
                    on_select,
                    on_close,
                    on_reorder,
                }
            }
            if let Some(extra) = trailing {
                div { class: "ms-auto flex shrink-0 items-center gap-1", {extra} }
            }
        }
    }
}

#[component]
fn TabStripTab(
    scope_id: usize,
    index: usize,
    item: TabStripItem,
    is_active: bool,
    tab_ids: Vec<String>,
    mut dragged_index: Signal<Option<usize>>,
    on_select: EventHandler<String>,
    on_close: Option<EventHandler<String>>,
    on_reorder: Option<EventHandler<(usize, usize)>>,
) -> Element {
    let tab_button_id = format!("vmux-tab-strip-{scope_id}-{}", item.id);
    let select_id = item.id.clone();
    let close_id = item.id.clone();
    let reorderable = on_reorder.is_some();
    let surface_class = if is_active {
        "bg-popover text-foreground shadow-xs ring-1 ring-inset ring-border dark:bg-card"
    } else {
        "text-muted-foreground hover:bg-surface-subtle hover:text-foreground"
    };

    rsx! {
        div {
            role: "tab",
            aria_selected: is_active,
            draggable: reorderable,
            "data-vmux-tab-id": "{item.id}",
            "data-active": if is_active { "true" } else { "false" },
            "data-pinned": if item.pinned { "true" } else { "false" },
            "data-dirty": if item.dirty { "true" } else { "false" },
            class: cn([
                "inline-flex h-7 shrink-0 select-none items-center gap-1.5 rounded-md px-2.5 text-ui-xs font-medium transition-colors duration-150 motion-reduce:transition-none",
                surface_class,
            ]),
            ondragstart: move |_| {
                if reorderable {
                    dragged_index.set(Some(index));
                }
            },
            ondragover: move |event: DragEvent| {
                if reorderable {
                    event.prevent_default();
                }
            },
            ondrop: move |event: DragEvent| {
                if let (Some(from), Some(handler)) = (dragged_index(), on_reorder) {
                    event.prevent_default();
                    dragged_index.set(None);
                    if from != index {
                        handler.call((from, index));
                    }
                }
            },
            ondragend: move |_| dragged_index.set(None),
            button {
                id: "{tab_button_id}",
                r#type: "button",
                tabindex: if is_active { "0" } else { "-1" },
                "data-vmux-tab-select": "{item.id}",
                class: "inline-flex cursor-pointer items-center gap-1.5 truncate rounded focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                onclick: move |_| on_select.call(select_id.clone()),
                onkeydown: move |event: KeyboardEvent| {
                    let is_rtl = crate::i18n::Locale::current().direction()
                        == unic_langid::CharacterDirection::RTL;
                    if event.modifiers().alt()
                        && let Some(handler) = on_reorder
                    {
                        let delta = match event.key() {
                            Key::ArrowLeft => Some(if is_rtl { 1 } else { -1 }),
                            Key::ArrowRight => Some(if is_rtl { -1 } else { 1 }),
                            _ => None,
                        };
                        if let Some(step) = delta
                            && let Some(target) =
                                TabStripItem::reorder_target(tab_ids.len(), index, step)
                        {
                            event.prevent_default();
                            handler.call((index, target));
                            return;
                        }
                    }
                    let enabled = vec![true; tab_ids.len()];
                    let roving = RovingTabindex::new(RovingOrientation::Horizontal, true, is_rtl);
                    if let Some(next_idx) = roving.next_index(&enabled, Some(index), &event.key())
                        && let Some(target) = tab_ids.get(next_idx)
                    {
                        event.prevent_default();
                        on_select.call(target.clone());
                        HostBinding::focus_element(&format!("vmux-tab-strip-{scope_id}-{target}"));
                    }
                },
                if item.pinned {
                    span {
                        aria_hidden: "true",
                        "data-vmux-tab-pinned": "",
                        class: "size-1.5 shrink-0 rounded-sm bg-muted-foreground/75",
                    }
                }
                if item.dirty {
                    span {
                        aria_hidden: "true",
                        "data-vmux-tab-dirty": "",
                        class: "size-1.5 shrink-0 rounded-full bg-primary",
                    }
                }
                span { class: "truncate", "{item.label}" }
                if let Some(badge) = &item.badge {
                    span {
                        "data-vmux-tab-badge": "",
                        class: "rounded bg-surface-hover px-1 py-0.5 font-mono text-[10px] text-muted-foreground",
                        "{badge}"
                    }
                }
            }
            if item.closable && !item.pinned && let Some(handler) = on_close {
                button {
                    r#type: "button",
                    aria_label: translate("tabs-close"),
                    "data-vmux-tab-close": "{item.id}",
                    class: "ms-0.5 inline-flex size-4 cursor-pointer items-center justify-center rounded text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                    onclick: move |_| handler.call(close_id.clone()),
                    LineIconView {
                        icon: LineIcon::X,
                        class: "size-3".to_string(),
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{AttributeValue, Event, Mutation, VirtualDom};
    use dioxus_html::{
        Code, EventData, Location, Modifiers, SerializedHtmlEventConverter, SerializedKeyboardData,
        SerializedMouseData,
    };

    fn sample_tabs() -> Vec<TabStripItem> {
        vec![
            TabStripItem {
                id: "pin".into(),
                label: "main.rs".into(),
                dirty: false,
                pinned: true,
                badge: None,
                closable: true,
                active: false,
            },
            TabStripItem {
                id: "edit".into(),
                label: "editor.rs".into(),
                dirty: true,
                pinned: false,
                badge: Some("3".into()),
                closable: true,
                active: true,
            },
            TabStripItem {
                id: "log".into(),
                label: "output".into(),
                dirty: false,
                pinned: false,
                badge: None,
                closable: true,
                active: false,
            },
        ]
    }

    #[component]
    fn TabStripFixture() -> Element {
        let mut selected = use_signal(|| "edit".to_string());
        let mut closed = use_signal(String::new);
        let mut reordered = use_signal(String::new);
        rsx! {
            TabStrip {
                items: sample_tabs(),
                active_id: Some(selected()),
                on_select: move |id| selected.set(id),
                on_close: move |id| closed.set(id),
                on_reorder: move |(from, to)| reordered.set(format!("{from}:{to}")),
            }
            div { "selected={selected} closed={closed} reordered={reordered}" }
        }
    }

    #[test]
    fn tab_strip_renders_pinned_dirty_badge_and_aria_roles() {
        let mut dom = VirtualDom::new(TabStripFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"tablist\""), "{html}");
        assert!(html.contains("role=\"tab\""), "{html}");
        assert!(html.contains("data-pinned=\"true\""), "{html}");
        assert!(html.contains("data-vmux-tab-dirty"), "{html}");
        assert!(html.contains("data-vmux-tab-badge"), "{html}");
        assert!(!html.contains("data-vmux-tab-close=\"pin\""), "{html}");
        assert!(html.contains("data-vmux-tab-close=\"edit\""), "{html}");
    }

    #[test]
    fn tab_strip_handles_roving_keyboard_close_and_alt_reorder() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(TabStripFixture);
        let rendered = dom.rebuild_to_vec();
        let find_by_attr = |attr_name: &str, expected: &str| {
            rendered.edits.iter().find_map(|edit| match edit {
                Mutation::SetAttribute {
                    name,
                    value: AttributeValue::Text(text),
                    id,
                    ..
                } if *name == attr_name && text == expected => Some(*id),
                _ => None,
            })
        };
        let edit_btn = find_by_attr("data-vmux-tab-select", "edit").expect("edit tab button");
        let close_btn = find_by_attr("data-vmux-tab-close", "log").expect("log close button");

        let alt_left = EventData::Keyboard(SerializedKeyboardData::new(
            Key::ArrowLeft,
            Code::ArrowLeft,
            Location::Standard,
            false,
            Modifiers::ALT,
            false,
        ));
        dom.runtime()
            .handle_event("keydown", Event::new(alt_left.into_any(), true), edit_btn);
        let arrow_right = EventData::Keyboard(SerializedKeyboardData::new(
            Key::ArrowRight,
            Code::ArrowRight,
            Location::Standard,
            false,
            Modifiers::empty(),
            false,
        ));
        dom.runtime().handle_event(
            "keydown",
            Event::new(arrow_right.into_any(), true),
            edit_btn,
        );
        let click = Event::new(
            EventData::Mouse(SerializedMouseData::default()).into_any(),
            true,
        );
        dom.runtime().handle_event("click", click, close_btn);
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains("selected=log closed=log reordered=1:0"),
            "{html}"
        );
    }
}
