use crate::cn::cn;
use crate::components::floating::FloatingCollision;
use crate::components::motion::use_presence;
use crate::components::popup::use_dismissal;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use crate::ime::{ImeComposition, ImeKeyHandled, use_ime_guard};
use crate::transport::{DismissWatch, HostEffect};
use dioxus::core::current_scope_id;
use dioxus::prelude::*;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ComboboxItem {
    pub value: String,
    pub label: String,
    pub secondary: Option<String>,
    pub disabled: bool,
}

#[component]
pub fn Combobox(
    items: Vec<ComboboxItem>,
    selected: Vec<String>,
    on_change: EventHandler<Vec<String>>,
    #[props(default)] multiple: bool,
    #[props(default)] placeholder: String,
    #[props(default)] empty_label: String,
    #[props(default)] disabled: bool,
    #[props(default)] class: String,
) -> Element {
    let mut open = use_signal(|| false);
    let mut query = use_signal(String::new);
    let mut active_idx = use_signal(|| 0usize);
    let ime = use_ime_guard();
    let scope_id = use_hook(|| current_scope_id().0);
    let root_id = format!("vmux-combobox-{scope_id}");
    let listbox_id = format!("vmux-combobox-list-{scope_id}");
    let presence = use_presence(open(), 140);

    use_dismissal(open(), EventHandler::new(move |()| open.set(false)));

    let needle = query().trim().to_lowercase();
    let filtered: Vec<ComboboxItem> = items
        .iter()
        .filter(|item| {
            needle.is_empty()
                || item.label.to_lowercase().contains(&needle)
                || item.value.to_lowercase().contains(&needle)
        })
        .cloned()
        .collect();
    let enabled_indices: Vec<usize> = filtered
        .iter()
        .enumerate()
        .filter_map(|(idx, item)| (!item.disabled).then_some(idx))
        .collect();
    let enabled_count = enabled_indices.len();
    let safe_idx = if enabled_indices.contains(&active_idx()) {
        active_idx()
    } else {
        enabled_indices.first().copied().unwrap_or(0)
    };
    let resolved_placeholder = if placeholder.is_empty() {
        translate("common-select")
    } else {
        placeholder
    };
    let resolved_empty = if empty_label.is_empty() {
        translate("common-no-results")
    } else {
        empty_label
    };
    let selected_chips: Vec<(String, String)> = selected
        .iter()
        .map(|val| {
            let label = items
                .iter()
                .find(|item| &item.value == val)
                .map_or_else(|| val.clone(), |item| item.label.clone());
            (val.clone(), label)
        })
        .collect();
    let single_label = (!multiple)
        .then(|| selected_chips.first().map(|(_, label)| label.clone()))
        .flatten();
    let input_value = if open() {
        query()
    } else if let Some(label) = single_label {
        label
    } else {
        query()
    };

    let filtered_for_keys = filtered.clone();
    let enabled_for_keys = enabled_indices.clone();
    let selected_for_keys = selected.clone();

    rsx! {
        div {
            id: "{root_id}",
            "data-slot": "combobox",
            "data-state": presence.state,
            class: cn(["relative w-full", class.as_str()]),
            onkeydown: move |event: KeyboardEvent| {
                if open() && event.key() == Key::Escape {
                    event.prevent_default();
                    open.set(false);
                }
            },
            if open() {
                ComboboxOutsideDismiss {
                    root_id: root_id.clone(),
                    ondismiss: move |()| open.set(false),
                }
            }
            div {
                class: "flex min-h-8 w-full flex-wrap items-center gap-1 rounded-lg border border-control-border bg-control-bg px-2 py-1 text-ui text-foreground shadow-xs transition-[border-color,box-shadow] duration-150 focus-within:border-control-border-focus focus-within:ring-1 focus-within:ring-border-strong",
                if multiple {
                    for (chip_val, chip_label) in selected_chips {
                        {
                            let remove_val = chip_val.clone();
                            let current_sel = selected.clone();
                            rsx! {
                                span {
                                    key: "chip-{chip_val}",
                                    class: "inline-flex items-center gap-1 rounded-md bg-surface-hover px-1.5 py-0.5 text-ui-xs font-medium text-foreground ring-1 ring-inset ring-border",
                                    "{chip_label}"
                                    button {
                                        r#type: "button",
                                        disabled,
                                        aria_label: translate("common-remove"),
                                        class: "inline-flex size-3.5 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-surface-active hover:text-foreground focus:outline-none focus-visible:ring-1 focus-visible:ring-ring/45",
                                        onclick: move |event: MouseEvent| {
                                            event.stop_propagation();
                                            let mut next = current_sel.clone();
                                            next.retain(|item| item != &remove_val);
                                            on_change.call(next);
                                        },
                                        "×"
                                    }
                                }
                            }
                        }
                    }
                }
                input {
                    role: "combobox",
                    aria_expanded: open(),
                    aria_controls: "{listbox_id}",
                    aria_autocomplete: "list",
                    disabled,
                    value: "{input_value}",
                    placeholder: "{resolved_placeholder}",
                    class: "min-w-20 flex-1 border-0 bg-transparent text-ui text-foreground outline-none placeholder:text-muted-foreground/60 disabled:cursor-not-allowed",
                    onfocus: move |_| {
                        if !disabled {
                            open.set(true);
                        }
                    },
                    oncompositionstart: move |_| {
                        let _ = ImeComposition::from((ime, true));
                    },
                    oncompositionend: move |_| {
                        let _ = ImeComposition::from((ime, false));
                    },
                    oninput: move |event: FormEvent| {
                        query.set(event.value());
                        active_idx.set(0);
                        open.set(true);
                    },
                    onkeydown: move |event: KeyboardEvent| {
                        if disabled || ImeKeyHandled::from((ime, &event)).0 {
                            return;
                        }
                        match event.key() {
                            Key::ArrowDown => {
                                event.prevent_default();
                                open.set(true);
                                if !enabled_for_keys.is_empty() {
                                    let pos = enabled_for_keys
                                        .iter()
                                        .position(|&idx| idx == safe_idx)
                                        .map_or(0, |p| (p + 1) % enabled_for_keys.len());
                                    active_idx.set(enabled_for_keys[pos]);
                                }
                            }
                            Key::ArrowUp => {
                                event.prevent_default();
                                open.set(true);
                                if !enabled_for_keys.is_empty() {
                                    let pos = enabled_for_keys
                                        .iter()
                                        .position(|&idx| idx == safe_idx)
                                        .map_or(enabled_for_keys.len() - 1, |p| {
                                            if p == 0 {
                                                enabled_for_keys.len() - 1
                                            } else {
                                                p - 1
                                            }
                                        });
                                    active_idx.set(enabled_for_keys[pos]);
                                }
                            }
                            Key::Enter => {
                                if open()
                                    && let Some(item) = filtered_for_keys.get(safe_idx)
                                    && !item.disabled
                                {
                                    event.prevent_default();
                                    let mut next = selected_for_keys.clone();
                                    if multiple {
                                        if let Some(pos) = next.iter().position(|v| v == &item.value) {
                                            next.remove(pos);
                                        } else {
                                            next.push(item.value.clone());
                                        }
                                        query.set(String::new());
                                    } else {
                                        next = vec![item.value.clone()];
                                        query.set(String::new());
                                        open.set(false);
                                    }
                                    on_change.call(next);
                                }
                            }
                            Key::Backspace if multiple && query().is_empty() && !selected_for_keys.is_empty() => {
                                let mut next = selected_for_keys.clone();
                                next.pop();
                                on_change.call(next);
                            }
                            Key::Escape => {
                                event.prevent_default();
                                open.set(false);
                            }
                            _ => {}
                        }
                    },
                }
                button {
                    r#type: "button",
                    tabindex: "-1",
                    disabled,
                    aria_label: if open() { translate("common-close") } else { translate("common-open") },
                    class: "inline-flex size-5 shrink-0 cursor-pointer items-center justify-center rounded text-muted-foreground hover:text-foreground",
                    onclick: move |event: MouseEvent| {
                        event.stop_propagation();
                        if !disabled {
                            open.set(!open());
                        }
                    },
                    LineIconView { icon: LineIcon::ChevronDown, class: "size-3.5".to_string() }
                }
            }
            if presence.mounted {
                {
                    let list_mount_id = listbox_id.clone();
                    rsx! {
                        div {
                            id: "{listbox_id}",
                            role: "listbox",
                            aria_multiselectable: multiple.then_some("true"),
                            "data-slot": "combobox-list",
                            "data-state": presence.state,
                            onmounted: move |_| {
                                let _ = bool::from(HostEffect::from(FloatingCollision::from(
                                    list_mount_id.clone(),
                                )));
                            },
                            onclick: move |event: MouseEvent| event.stop_propagation(),
                            class: "vmux-scroll-area absolute inset-x-0 top-full z-[90] mt-1.5 max-h-60 overflow-y-auto rounded-xl border border-border bg-popover p-1 text-start shadow-[var(--shadow-popover)] data-[state=open]:animate-[vmux-popup-in_160ms_var(--ease-out)_forwards] data-[state=closed]:pointer-events-none data-[state=closed]:animate-[vmux-popup-out_140ms_ease-in_forwards] motion-reduce:animate-none",
                    if filtered.is_empty() || enabled_count == 0 {
                        div { class: "px-2.5 py-4 text-center text-ui-xs text-muted-foreground", "{resolved_empty}" }
                    } else {
                        for (idx, item) in filtered.into_iter().enumerate() {
                            {
                                let is_selected = selected.iter().any(|v| v == &item.value);
                                let is_highlighted = idx == safe_idx;
                                let item_val = item.value.clone();
                                let current_sel = selected.clone();
                                let item_disabled = item.disabled;
                                let row_class = if item_disabled {
                                    "flex w-full cursor-not-allowed items-center justify-between gap-2 rounded-md px-2.5 py-1.5 text-start text-ui-sm text-muted-foreground/50"
                                } else if is_highlighted {
                                    "flex w-full cursor-pointer items-center justify-between gap-2 rounded-md bg-surface-hover px-2.5 py-1.5 text-start text-ui-sm text-foreground"
                                } else {
                                    "flex w-full cursor-pointer items-center justify-between gap-2 rounded-md px-2.5 py-1.5 text-start text-ui-sm text-foreground-secondary hover:bg-surface-hover hover:text-foreground"
                                };
                                rsx! {
                                    button {
                                        key: "opt-{item.value}",
                                        r#type: "button",
                                        role: "option",
                                        disabled: item_disabled,
                                        aria_selected: is_selected,
                                        class: row_class,
                                        onmouseenter: move |_| active_idx.set(idx),
                                        onclick: move |_| {
                                            if item_disabled {
                                                return;
                                            }
                                            let mut next = current_sel.clone();
                                            if multiple {
                                                if let Some(pos) = next.iter().position(|v| v == &item_val) {
                                                    next.remove(pos);
                                                } else {
                                                    next.push(item_val.clone());
                                                }
                                                query.set(String::new());
                                            } else {
                                                next = vec![item_val.clone()];
                                                query.set(String::new());
                                                open.set(false);
                                            }
                                            on_change.call(next);
                                        },
                                        div { class: "min-w-0 flex-1",
                                            div { class: "truncate font-medium", "{item.label}" }
                                            if let Some(secondary) = &item.secondary {
                                                div { class: "truncate text-ui-xs text-muted-foreground", "{secondary}" }
                                            }
                                        }
                                        if is_selected {
                                            LineIconView { icon: LineIcon::Check, class: "size-3.5 shrink-0 text-primary".to_string() }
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
        }
    }
}

#[component]
fn ComboboxOutsideDismiss(root_id: String, ondismiss: EventHandler<()>) -> Element {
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
    fn ComboboxDemo() -> Element {
        rsx! {
            Combobox {
                multiple: true,
                selected: vec!["rust".into()],
                on_change: move |_| {},
                items: vec![
                    ComboboxItem {
                        value: "rust".into(),
                        label: "Rust".into(),
                        ..ComboboxItem::default()
                    },
                    ComboboxItem {
                        value: "ts".into(),
                        label: "TypeScript".into(),
                        ..ComboboxItem::default()
                    },
                ],
            }
        }
    }

    #[test]
    fn combobox_renders_role_and_selected_chip() {
        let mut dom = VirtualDom::new(ComboboxDemo);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"combobox\""), "{html}");
        assert!(html.contains("Rust"), "{html}");
    }
}
