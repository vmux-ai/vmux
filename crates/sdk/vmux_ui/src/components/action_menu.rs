use crate::cn::cn;
use crate::components::a11y::{RovingNext, RovingOrientation, RovingTabindex};
use crate::components::kbd::Kbd;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ActionMenuItem {
    pub id: String,
    pub label: String,
    pub shortcut: Option<String>,
    pub icon: Option<String>,
    pub destructive: bool,
    pub disabled: bool,
    pub group: Option<String>,
    pub separator_before: bool,
}

#[component]
pub fn ActionMenu(
    items: Vec<ActionMenuItem>,
    on_select: EventHandler<String>,
    #[props(default)] on_dismiss: Option<EventHandler<()>>,
    #[props(default)] searchable: bool,
    #[props(default)] search_placeholder: String,
    #[props(default)] empty_label: String,
    #[props(default)] aria_label: String,
    #[props(default)] class: String,
) -> Element {
    let mut query = use_signal(String::new);
    let mut active_index = use_signal(|| None::<usize>);
    let needle = query().trim().to_ascii_lowercase();
    let visible: Vec<ActionMenuItem> = if needle.is_empty() {
        items
    } else {
        items
            .into_iter()
            .filter(|item| {
                item.label.to_ascii_lowercase().contains(&needle)
                    || item.id.to_ascii_lowercase().contains(&needle)
                    || item
                        .group
                        .as_deref()
                        .is_some_and(|group| group.to_ascii_lowercase().contains(&needle))
            })
            .collect()
    };
    let resolve_active = |list: &[ActionMenuItem], candidate: Option<usize>| -> Option<usize> {
        if let Some(index) = candidate
            && list.get(index).is_some_and(|item| !item.disabled)
        {
            return Some(index);
        }
        list.iter().position(|item| !item.disabled)
    };
    let current_active = resolve_active(&visible, active_index());
    let placeholder = if search_placeholder.is_empty() {
        translate("command-search")
    } else {
        search_placeholder
    };
    let empty_text = if empty_label.is_empty() {
        translate("common-no-results")
    } else {
        empty_label
    };
    let nav_items = visible.clone();
    let handle_key = move |event: KeyboardEvent| {
        let key = event.key();
        if key == Key::Escape {
            event.prevent_default();
            event.stop_propagation();
            if let Some(dismiss) = on_dismiss {
                dismiss.call(());
            } else if !query().is_empty() {
                query.set(String::new());
                active_index.set(None);
            }
            return;
        }
        if key == Key::Enter {
            let active = resolve_active(&nav_items, active_index());
            if let Some(item) = active.and_then(|idx| nav_items.get(idx))
                && !item.disabled
            {
                event.prevent_default();
                event.stop_propagation();
                on_select.call(item.id.clone());
            }
            return;
        }
        let mask: Vec<bool> = nav_items.iter().map(|item| !item.disabled).collect();
        let current = resolve_active(&nav_items, active_index());
        let roving = RovingTabindex {
            orientation: RovingOrientation::Vertical,
            wrap: true,
            rtl: false,
        };
        if let Some(next) = RovingNext::from((roving, mask.as_slice(), current, &key)).0 {
            event.prevent_default();
            event.stop_propagation();
            active_index.set(Some(next));
        }
    };

    rsx! {
        div {
            "data-vmux-action-menu": "",
            tabindex: "-1",
            class: cn([
                "flex w-60 flex-col rounded-xl border border-border bg-popover p-1 text-foreground shadow-[var(--shadow-popover)] focus:outline-none",
                class.as_str(),
            ]),
            onkeydown: handle_key,
            if searchable {
                ActionMenuSearch {
                    value: query(),
                    placeholder,
                    on_change: move |next: String| {
                        query.set(next);
                        active_index.set(None);
                    },
                }
            }
            div {
                role: "menu",
                aria_orientation: "vertical",
                aria_label: (!aria_label.is_empty()).then_some(aria_label),
                class: "flex max-h-72 flex-col overflow-y-auto",
                if visible.is_empty() {
                    div {
                        "data-vmux-action-menu-empty": "",
                        class: "px-2.5 py-4 text-center text-ui-xs text-muted-foreground",
                        "{empty_text}"
                    }
                } else {
                    for (index, item) in visible.iter().enumerate() {
                        {
                            let prev_group = index
                                .checked_sub(1)
                                .and_then(|prev| visible.get(prev))
                                .and_then(|prev| prev.group.as_deref());
                            let current_group = item.group.as_deref();
                            let group_changed = current_group.is_some() && current_group != prev_group;
                            let show_separator = item.separator_before || (index > 0 && group_changed);
                            let is_active = current_active == Some(index);
                            rsx! {
                                div {
                                    key: "entry-{item.id}",
                                    class: "contents",
                                    if show_separator {
                                        div {
                                            role: "separator",
                                            class: "my-1 h-px bg-border-subtle",
                                        }
                                    }
                                    if group_changed && let Some(group_name) = current_group {
                                        div {
                                            "data-vmux-action-menu-group": "{group_name}",
                                            class: "px-2 pb-0.5 pt-1 text-[10px] font-medium uppercase tracking-wider text-muted-foreground/80",
                                            "{group_name}"
                                        }
                                    }
                                    ActionMenuRow {
                                        item: item.clone(),
                                        active: is_active,
                                        on_hover: move |()| active_index.set(Some(index)),
                                        on_select,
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

#[component]
fn ActionMenuSearch(
    value: String,
    placeholder: String,
    on_change: EventHandler<String>,
) -> Element {
    rsx! {
        div { class: "mb-1 flex items-center gap-1.5 border-b border-border-subtle px-2 pb-1.5 pt-1",
            LineIconView {
                icon: LineIcon::Search,
                class: "size-3.5 shrink-0 text-muted-foreground".to_string(),
            }
            input {
                r#type: "text",
                value: "{value}",
                placeholder: "{placeholder}",
                aria_label: "{placeholder}",
                "data-vmux-action-menu-search": "",
                class: "w-full bg-transparent text-ui-xs text-foreground placeholder:text-muted-foreground/65 focus:outline-none",
                oninput: move |event: FormEvent| on_change.call(event.value()),
            }
        }
    }
}

#[component]
fn ActionMenuRow(
    item: ActionMenuItem,
    active: bool,
    on_hover: EventHandler<()>,
    on_select: EventHandler<String>,
) -> Element {
    let select_id = item.id.clone();
    let tone = if item.disabled {
        "cursor-not-allowed text-muted-foreground/45"
    } else if item.destructive {
        if active {
            "bg-destructive-subtle text-destructive"
        } else {
            "text-destructive hover:bg-destructive-subtle"
        }
    } else if active {
        "bg-surface-hover text-foreground"
    } else {
        "text-foreground-secondary hover:bg-surface-hover hover:text-foreground"
    };

    rsx! {
        button {
            r#type: "button",
            role: "menuitem",
            disabled: item.disabled,
            aria_disabled: item.disabled,
            tabindex: if active && !item.disabled { "0" } else { "-1" },
            "data-vmux-action-menu-item": "{item.id}",
            "data-active": if active { "true" } else { "false" },
            "data-destructive": if item.destructive { "true" } else { "false" },
            class: cn([
                "flex w-full cursor-pointer items-center gap-2 rounded-md px-2 py-1.5 text-start text-ui-xs transition-colors focus:outline-none focus-visible:ring-2 focus-visible:ring-ring/45",
                tone,
            ]),
            onpointerenter: move |_| {
                if !item.disabled {
                    on_hover.call(());
                }
            },
            onclick: move |_| {
                if !item.disabled {
                    on_select.call(select_id.clone());
                }
            },
            if let Some(icon_name) = item.icon {
                ActionMenuIcon { name: icon_name }
            }
            span { class: "min-w-0 flex-1 truncate", "{item.label}" }
            if let Some(shortcut) = item.shortcut {
                Kbd { label: shortcut, class: "shrink-0".to_string() }
            }
        }
    }
}

#[component]
fn ActionMenuIcon(name: String) -> Element {
    if let Some(icon) = LineIcon::parse(&name) {
        return rsx! {
            LineIconView {
                icon,
                class: "size-3.5 shrink-0".to_string(),
            }
        };
    }
    rsx! {
        span {
            aria_hidden: "true",
            class: "inline-flex size-3.5 shrink-0 items-center justify-center text-[11px]",
            "{name}"
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::{Event, Mutation, VirtualDom};
    use dioxus_html::{
        Code, EventData, Location, Modifiers, SerializedFormData, SerializedHtmlEventConverter,
        SerializedKeyboardData,
    };

    fn sample_items() -> Vec<ActionMenuItem> {
        vec![
            ActionMenuItem {
                id: "rename".into(),
                label: "Rename".into(),
                shortcut: Some("F2".into()),
                icon: Some("Pencil".into()),
                destructive: false,
                disabled: false,
                group: Some("Edit".into()),
                separator_before: false,
            },
            ActionMenuItem {
                id: "locked".into(),
                label: "Duplicate".into(),
                shortcut: None,
                icon: None,
                destructive: false,
                disabled: true,
                group: Some("Edit".into()),
                separator_before: false,
            },
            ActionMenuItem {
                id: "delete".into(),
                label: "Delete".into(),
                shortcut: Some("Del".into()),
                icon: Some("Trash".into()),
                destructive: true,
                disabled: false,
                group: Some("Danger".into()),
                separator_before: true,
            },
        ]
    }

    #[component]
    fn ActionMenuFixture() -> Element {
        let mut selected = use_signal(String::new);
        let mut dismissed = use_signal(|| 0usize);
        rsx! {
            ActionMenu {
                items: sample_items(),
                searchable: true,
                on_select: move |id| selected.set(id),
                on_dismiss: move |_| dismissed.set(dismissed() + 1),
            }
            div { "selected={selected} dismissed={dismissed}" }
        }
    }

    #[test]
    fn action_menu_filters_items_case_insensitively_by_label_id_and_group() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(ActionMenuFixture);
        let rendered = dom.rebuild_to_vec();
        let input_id = rendered
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if *name == "input" => Some(*id),
                _ => None,
            })
            .expect("search input listener");

        for (query, expected, excluded) in [
            ("ren", "rename", "delete"),
            ("danger", "delete", "rename"),
            ("locked", "locked", "rename"),
        ] {
            let input_data =
                EventData::Form(SerializedFormData::new(query.to_string(), Vec::new()));
            dom.runtime()
                .handle_event("input", Event::new(input_data.into_any(), true), input_id);
            dom.render_immediate_to_vec();
            let html = dioxus_ssr::render(&dom);
            assert!(
                html.contains(&format!("data-vmux-action-menu-item=\"{expected}\"")),
                "query={query}: {html}"
            );
            assert!(
                !html.contains(&format!("data-vmux-action-menu-item=\"{excluded}\"")),
                "query={query}: {html}"
            );
        }
    }

    #[test]
    fn action_menu_keyboard_skips_disabled_selects_with_enter_and_dismisses_with_escape() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(ActionMenuFixture);
        let rendered = dom.rebuild_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"menu\""), "{html}");
        assert!(html.contains("role=\"menuitem\""), "{html}");
        assert!(html.contains("role=\"separator\""), "{html}");
        assert!(
            html.contains("data-vmux-action-menu-group=\"Edit\""),
            "{html}"
        );
        assert!(html.contains("F2"), "{html}");

        let keydown_id = rendered
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if *name == "keydown" => Some(*id),
                _ => None,
            })
            .expect("action menu keydown listener");

        let send_key = |dom: &mut VirtualDom, key: Key, code: Code| {
            let data = EventData::Keyboard(SerializedKeyboardData::new(
                key,
                code,
                Location::Standard,
                false,
                Modifiers::empty(),
                false,
            ));
            dom.runtime()
                .handle_event("keydown", Event::new(data.into_any(), true), keydown_id);
            dom.render_immediate_to_vec();
        };

        send_key(&mut dom, Key::ArrowDown, Code::ArrowDown);
        send_key(&mut dom, Key::Enter, Code::Enter);
        send_key(&mut dom, Key::Escape, Code::Escape);
        let updated = dioxus_ssr::render(&dom);
        assert!(updated.contains("selected=delete dismissed=1"), "{updated}");
    }

    #[test]
    fn action_menu_search_input_filters_rendered_rows() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(ActionMenuFixture);
        let rendered = dom.rebuild_to_vec();
        let input_id = rendered
            .edits
            .iter()
            .find_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if *name == "input" => Some(*id),
                _ => None,
            })
            .expect("search input listener");
        let input_data = EventData::Form(SerializedFormData::new("delete".to_string(), Vec::new()));
        dom.runtime()
            .handle_event("input", Event::new(input_data.into_any(), true), input_id);
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(
            html.contains("data-vmux-action-menu-item=\"delete\""),
            "{html}"
        );
        assert!(
            !html.contains("data-vmux-action-menu-item=\"rename\""),
            "{html}"
        );
    }
}
