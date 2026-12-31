use std::collections::VecDeque;

use dioxus::core::{Task, current_scope_id};
use dioxus::prelude::*;

use crate::ime::{ImeComposition, ImeKeyHandled, use_ime_guard};

use crate::components::dropdown::{Dropdown, DropdownOption, DropdownPopup, DropdownSelector};
use crate::components::filter::FilterTrigger;
use crate::components::page::PageToolbarRow;
use crate::components::tooltip::Tooltip;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use crate::platform::Platform;
use crate::transport::DismissWatch;

#[component]
pub fn ManagerSearchRow(#[props(default)] compact: bool, children: Element) -> Element {
    rsx! {
        PageToolbarRow {
            class: if compact {
                "relative w-full min-h-8 px-2 py-0.5".to_string()
            } else {
                "relative w-full min-h-11 px-2 py-2".to_string()
            },
            {children}
        }
    }
}

#[component]
pub fn ManagerSearch(
    value: String,
    placeholder: String,
    #[props(default)] disabled: bool,
    #[props(default)] inherit_color: bool,
    #[props(default)] id: Option<String>,
    #[props(default)] autofocus: bool,
    #[props(default)] onsearch: Option<EventHandler<String>>,
    #[props(default)] ondebounced: Option<EventHandler<String>>,
    #[props(default = 150)] debounce_ms: u32,
    onkeydown: Option<EventHandler<KeyboardEvent>>,
    #[props(default = rsx! {})] prefix: Element,
    #[props(default = rsx! {})] suffix: Element,
) -> Element {
    let mut draft = use_signal(|| value.clone());
    let mut inflight = use_signal(VecDeque::<String>::new);
    let mut pending = use_signal(|| None::<Task>);
    let generated_id = use_hook(|| format!("vmux-manager-search-input-{}", current_scope_id().0));
    let ime = use_ime_guard();
    let id = id.unwrap_or(generated_id);
    use_effect(use_reactive!(|value| {
        let mut queue = inflight.write();
        if let Some(position) = queue.iter().position(|entry| entry == &value) {
            queue.drain(..=position);
            return;
        }
        queue.clear();
        drop(queue);
        if *draft.peek() != value {
            draft.set(value);
        }
    }));
    use_drop(move || {
        if let Some(task) = pending.write().take() {
            task.cancel();
        }
    });
    let class = "group/manager-search relative z-30 flex h-7 min-w-0 flex-1 items-center gap-1.5 rounded-md border border-transparent px-1.5 transition-colors duration-100 hover:border-border-subtle hover:bg-surface-subtle focus-within:border-border focus-within:bg-card motion-reduce:transition-none";
    let input_class = if inherit_color {
        "h-full w-full min-w-0 flex-1 truncate bg-transparent text-ui text-inherit outline-none placeholder:text-current placeholder:opacity-60"
    } else {
        "h-full w-full min-w-0 flex-1 truncate bg-transparent text-ui text-foreground outline-none placeholder:text-muted-foreground/55"
    };
    rsx! {
        div { class, "data-vmux-search-active": if draft().is_empty() { "false" } else { "true" },
            label { r#for: id.clone(), class: "flex h-full shrink-0 cursor-text items-center",
                LineIconView {
                    icon: LineIcon::Search,
                    class: if inherit_color {
                        "size-3.5 shrink-0 opacity-70"
                    } else {
                        "size-3.5 shrink-0 text-muted-foreground/70 transition-colors duration-100 group-focus-within/manager-search:text-foreground"
                    },
                }
            }
            {prefix}
            label { r#for: id.clone(), class: "flex h-full min-w-0 flex-1 cursor-text items-center",
                input {
                    id,
                    r#type: "search",
                    class: input_class,
                    aria_label: placeholder.clone(),
                    placeholder,
                    value: draft(),
                    autofocus,
                    disabled,
                    autocomplete: "off",
                    spellcheck: "false",
                    oncompositionstart: move |_| {
                        let _ = ImeComposition::from((ime, true));
                    },
                    oncompositionend: move |_| {
                        let _ = ImeComposition::from((ime, false));
                    },
                    oninput: move |event: FormEvent| {
                        if disabled {
                            return;
                        }
                        let query = event.value();
                        {
                            let mut queue = inflight.write();
                            if queue.len() >= 32 {
                                queue.pop_front();
                            }
                            queue.push_back(query.clone());
                        }
                        draft.set(query.clone());
                        if let Some(handler) = onsearch {
                            handler.call(query.clone());
                        }
                        if let Some(task) = pending.write().take() {
                            task.cancel();
                        }
                        let Some(handler) = ondebounced else {
                            return;
                        };
                        if debounce_ms == 0 {
                            handler.call(query);
                            return;
                        }
                        pending.set(Some(spawn(async move {
                            Platform::Sleep(debounce_ms).await;
                            handler.call(query);
                        })));
                    },
                    onkeydown: move |event| {
                        event.stop_propagation();
                        if disabled || ImeKeyHandled::from((ime, &event)).0 {
                            return;
                        }
                        if let Some(handler) = &onkeydown {
                            handler.call(event);
                        }
                    },
                }
            }
            {suffix}
        }
    }
}

#[component]
pub fn ManagerIconButton(
    label: String,
    #[props(default)] active: bool,
    #[props(default)] disabled: bool,
    onclick: EventHandler<MouseEvent>,
    children: Element,
) -> Element {
    let class = if active {
        "flex size-6 shrink-0 items-center justify-center rounded-md bg-surface-hover text-foreground"
    } else {
        "flex size-6 shrink-0 items-center justify-center rounded-md text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground"
    };
    rsx! {
        Tooltip { label: label.clone(),
            button {
                r#type: "button",
                class,
                aria_label: label,
                aria_pressed: active,
                disabled,
                onkeydown: move |event| {
                    if event.key() == Key::Enter || matches!(event.key(), Key::Character(key) if key == " ") {
                        event.stop_propagation();
                    }
                },
                onclick: move |event| onclick.call(event),
                {children}
            }
        }
    }
}

#[component]
pub fn ManagerAddButton(
    label: String,
    #[props(default = LineIcon::Plus)] icon: LineIcon,
    #[props(default)] active: bool,
    #[props(default)] disabled: bool,
    onclick: EventHandler<MouseEvent>,
) -> Element {
    rsx! {
        button {
            r#type: "button",
            class: "vmux-primary-action flex h-7 shrink-0 items-center gap-1.5 rounded-md px-2.5 text-ui-xs font-medium transition-opacity disabled:pointer-events-none disabled:opacity-40",
            aria_label: label.clone(),
            aria_pressed: active,
            disabled,
            onclick: move |event| onclick.call(event),
            LineIconView { icon, class: "size-3.5" }
            span { "{label}" }
        }
    }
}

#[component]
pub fn ManagerExpandableSearch(
    open: bool,
    active: bool,
    label: String,
    ontoggle: EventHandler<()>,
    ondismiss: EventHandler<()>,
    children: Element,
) -> Element {
    let root_id = format!("vmux-manager-search-{}", current_scope_id().0);
    let duration = crate::motion::Motion::CONTENT_MS;
    let class = if open {
        "relative z-[100] h-7 w-[min(28rem,45vw)] shrink-0"
    } else {
        "relative z-auto h-7 w-7 shrink-0"
    };
    rsx! {
        Dropdown {
            open,
            class: class.to_string(),
            keyboard_navigation: true,
            on_dismiss: move |_| ondismiss.call(()),
            div {
                id: root_id.clone(),
                class: "h-7 w-full",
                "data-vmux-search-open": if open { "true" } else { "false" },
                if open {
                    ManagerSearchDismiss {
                        root_id: root_id.clone(),
                        ondismiss: move |_| ondismiss.call(()),
                    }
                    div { style: "--vmux-motion-ms:{duration}ms;", class: "relative h-7 w-full animate-[dx-fade-in_var(--vmux-motion-ms)_ease-out_forwards] motion-reduce:animate-none", {children} }
                } else {
                    ManagerIconButton {
                        label,
                        active,
                        onclick: move |_| ontoggle.call(()),
                        LineIconView { icon: LineIcon::Search, class: "size-3.5".to_string() }
                    }
                }
            }
        }
    }
}

#[component]
fn ManagerSearchDismiss(root_id: String, ondismiss: EventHandler<()>) -> Element {
    use_future(move || {
        let root_id = root_id.clone();
        async move {
            if (DismissWatch::Outside {
                element: root_id,
                open_attribute: Some("data-vmux-search-open".to_string()),
            })
            .await
            {
                ondismiss.call(());
            }
        }
    });
    rsx! {}
}

#[component]
pub fn ManagerFilterSearch(
    value: String,
    placeholder: String,
    filter_open: bool,
    #[props(default)] filter_label: String,
    #[props(default = "w-72 p-0".to_string())] popup_class: String,
    onsearch: EventHandler<String>,
    #[props(default)] onkeydown: Option<EventHandler<KeyboardEvent>>,
    on_filter_toggle: EventHandler<()>,
    on_filter_dismiss: EventHandler<()>,
    children: Element,
) -> Element {
    let filter_label = if filter_label.is_empty() {
        translate("common-filter")
    } else {
        filter_label
    };
    rsx! {
        Dropdown {
            open: filter_open,
            keyboard_navigation: true,
            on_dismiss: move |_| on_filter_dismiss.call(()),
            ManagerSearchRow {
                ManagerSearch {
                    value,
                    placeholder,
                    onsearch,
                    onkeydown,
                    suffix: rsx! {
                        FilterTrigger {
                            label: filter_label,
                            active: filter_open,
                            onclick: move |_| on_filter_toggle.call(()),
                        }
                    },
                }
            }
            if filter_open {
                DropdownPopup { class: popup_class, {children} }
            }
        }
    }
}

#[component]
pub fn ManagerSearchAction(
    value: String,
    placeholder: String,
    onsearch: EventHandler<String>,
    #[props(default)] label: String,
    #[props(default)] active: bool,
    #[props(default)] onkeydown: Option<EventHandler<KeyboardEvent>>,
    #[props(default = rsx! {})] prefix: Element,
    #[props(default = rsx! {})] suffix: Element,
) -> Element {
    let mut open = use_signal(|| false);
    let label = if label.is_empty() {
        placeholder.clone()
    } else {
        label
    };
    rsx! {
        ManagerExpandableSearch {
            open: open(),
            active: active || !value.is_empty(),
            label,
            ontoggle: move |_| open.set(!open()),
            ondismiss: move |_| open.set(false),
            ManagerSearch {
                value,
                placeholder,
                autofocus: true,
                onsearch,
                onkeydown,
                prefix,
                suffix,
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ManagerSelectItem {
    pub value: String,
    pub label: String,
}

#[component]
pub fn ManagerSelect(
    items: Vec<ManagerSelectItem>,
    value: Option<String>,
    placeholder: String,
    #[props(default)] disabled: bool,
    onselect: EventHandler<String>,
) -> Element {
    let mut open = use_signal(|| false);
    let selected = value.unwrap_or_default();
    let empty = items.is_empty();
    let label = items
        .iter()
        .find(|item| item.value == selected)
        .map(|item| item.label.clone())
        .unwrap_or_else(|| placeholder.clone());
    let disabled = disabled || empty;

    rsx! {
        DropdownSelector {
            label,
            open: open(),
            active: !selected.is_empty(),
            disabled,
            always_show_indicator: true,
            class: "min-w-0".to_string(),
            trigger_class: "w-full min-w-28 justify-between border border-control-border bg-control-bg px-2.5 text-foreground shadow-xs hover:border-control-border-hover hover:bg-control-bg-hover focus-visible:border-control-border-focus focus-visible:ring-2 focus-visible:ring-ring/25".to_string(),
            popup_class: "max-h-80 min-w-40 overflow-y-auto p-1".to_string(),
            on_open_change: move |next| open.set(next),
            on_dismiss: move |_| open.set(false),
            for item in items {
                {
                    let item_selected = item.value == selected;
                    rsx! {
                        DropdownOption {
                            key: "{item.value}",
                            label: item.label,
                            selected: item_selected,
                            onclick: move |_| {
                                open.set(false);
                                onselect.call(item.value.clone());
                            },
                        }
                    }
                }
            }
        }
    }
}
