use crate::cn::cn;
use crate::components::badge::{Badge, BadgeSize, BadgeTone};
use crate::components::button::IconButton;
use crate::components::dialog::{DialogContent, DialogRoot, DialogTitle};
use crate::components::input::{Input, InputGroup, InputSize};
use crate::components::kbd::KeySequence;
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutEntry {
    pub id: String,
    pub label: String,
    pub description: String,
    pub keys: Vec<String>,
    pub keywords: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutGroup {
    pub scope: String,
    pub entries: Vec<ShortcutEntry>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShortcutFilter {
    pub query: String,
    pub scope: Option<String>,
}

#[component]
pub fn ShortcutOverlay(
    open: bool,
    groups: Vec<ShortcutGroup>,
    #[props(default)] query: String,
    #[props(default)] on_query_change: Option<EventHandler<String>>,
    #[props(default)] active_scope: Option<String>,
    #[props(default)] on_scope_change: Option<EventHandler<Option<String>>>,
    #[props(default)] title: String,
    #[props(default)] search_placeholder: String,
    #[props(default)] empty_label: String,
    #[props(default)] all_scopes_label: String,
    on_close: EventHandler<()>,
    #[props(default)] class: String,
) -> Element {
    let mut local_query = use_signal(|| query.clone());
    let mut local_scope = use_signal(|| active_scope.clone());
    if !open {
        return rsx! {};
    }
    let effective_query = if on_query_change.is_some() {
        query
    } else {
        local_query()
    };
    let effective_scope = if on_scope_change.is_some() {
        active_scope
    } else {
        local_scope()
    };
    let scope_names: Vec<String> = groups.iter().map(|group| group.scope.clone()).collect();
    let needle = effective_query.trim().to_lowercase();
    let scope_filter = effective_scope.as_deref().map(str::to_lowercase);
    let filtered: Vec<ShortcutGroup> = groups
        .iter()
        .filter(|group| {
            scope_filter
                .as_ref()
                .is_none_or(|wanted| group.scope.to_lowercase() == *wanted)
        })
        .filter_map(|group| {
            let scope_matches = !needle.is_empty() && group.scope.to_lowercase().contains(&needle);
            let entries: Vec<ShortcutEntry> = group
                .entries
                .iter()
                .filter(|entry| {
                    needle.is_empty()
                        || scope_matches
                        || entry.label.to_lowercase().contains(&needle)
                        || entry.description.to_lowercase().contains(&needle)
                        || entry
                            .keys
                            .iter()
                            .any(|key| key.to_lowercase().contains(&needle))
                        || entry
                            .keywords
                            .iter()
                            .any(|kw| kw.to_lowercase().contains(&needle))
                })
                .cloned()
                .collect();
            if entries.is_empty() {
                None
            } else {
                Some(ShortcutGroup {
                    scope: group.scope.clone(),
                    entries,
                })
            }
        })
        .collect();
    let visible_total: usize = filtered.iter().map(|group| group.entries.len()).sum();
    let resolved_title = if title.is_empty() {
        translate("shortcuts-title")
    } else {
        title
    };
    let resolved_placeholder = if search_placeholder.is_empty() {
        translate("shortcuts-search")
    } else {
        search_placeholder
    };
    let resolved_empty = if empty_label.is_empty() {
        translate("shortcuts-empty")
    } else {
        empty_label
    };
    let resolved_all = if all_scopes_label.is_empty() {
        translate("shortcuts-general")
    } else {
        all_scopes_label
    };

    rsx! {
        DialogRoot {
            open: true,
            on_open_change: Callback::new(move |next: bool| {
                if !next {
                    on_close.call(());
                }
            }),
            DialogContent {
                class: cn([
                    "max-w-2xl gap-0 overflow-hidden p-0 text-left",
                    class.as_str(),
                ]),
                div { class: "flex items-center justify-between gap-3 border-b border-border-subtle px-5 py-3.5",
                    div { class: "flex items-center gap-2.5",
                        DialogTitle { "{resolved_title}" }
                        Badge {
                            tone: BadgeTone::Neutral,
                            size: BadgeSize::Xs,
                            "{visible_total}"
                        }
                    }
                    div { class: "flex items-center gap-2",
                        KeySequence { keys: vec!["⌘".to_string(), "/".to_string()] }
                        IconButton {
                            label: translate("common-close"),
                            icon: LineIcon::X,
                            onclick: move |_| on_close.call(()),
                        }
                    }
                }
                div { class: "flex flex-col gap-2 border-b border-border-subtle bg-card/60 px-5 py-3",
                    InputGroup {
                        size: InputSize::Md,
                        leading: rsx! {
                            span { class: "pl-2.5 text-muted-foreground",
                                LineIconView { icon: LineIcon::Search, class: "size-3.5".to_string() }
                            }
                        },
                        Input {
                            size: InputSize::Md,
                            r#type: "search",
                            autofocus: true,
                            value: "{effective_query}",
                            placeholder: "{resolved_placeholder}",
                            aria_label: "{resolved_placeholder}",
                            oninput: move |event: FormEvent| {
                                let next = event.value();
                                if let Some(handler) = on_query_change {
                                    handler.call(next);
                                } else {
                                    local_query.set(next);
                                }
                            },
                        }
                    }
                    if scope_names.len() > 1 {
                        div {
                            role: "group",
                            aria_label: translate("common-filter"),
                            "data-vmux-shortcut-scopes": "",
                            class: "flex flex-wrap items-center gap-1.5",
                            button {
                                r#type: "button",
                                aria_pressed: effective_scope.is_none(),
                                class: if effective_scope.is_none() {
                                    "cursor-pointer rounded-full bg-primary-subtle px-2.5 py-0.5 text-ui-xs font-medium text-primary ring-1 ring-inset ring-primary-border"
                                } else {
                                    "cursor-pointer rounded-full bg-surface-subtle px-2.5 py-0.5 text-ui-xs font-medium text-muted-foreground ring-1 ring-inset ring-border hover:bg-surface-hover hover:text-foreground"
                                },
                                onclick: move |_| {
                                    if let Some(handler) = on_scope_change {
                                        handler.call(None);
                                    } else {
                                        local_scope.set(None);
                                    }
                                },
                                "{resolved_all}"
                            }
                            for scope_name in scope_names {
                                {
                                    let selected = effective_scope.as_deref() == Some(scope_name.as_str());
                                    let click_scope = scope_name.clone();
                                    rsx! {
                                        button {
                                            key: "{scope_name}",
                                            r#type: "button",
                                            aria_pressed: selected,
                                            "data-vmux-shortcut-scope": "{scope_name}",
                                            class: if selected {
                                                "cursor-pointer rounded-full bg-primary-subtle px-2.5 py-0.5 text-ui-xs font-medium text-primary ring-1 ring-inset ring-primary-border"
                                            } else {
                                                "cursor-pointer rounded-full bg-surface-subtle px-2.5 py-0.5 text-ui-xs font-medium text-muted-foreground ring-1 ring-inset ring-border hover:bg-surface-hover hover:text-foreground"
                                            },
                                            onclick: move |_| {
                                                let next = Some(click_scope.clone());
                                                if let Some(handler) = on_scope_change {
                                                    handler.call(next);
                                                } else {
                                                    local_scope.set(next);
                                                }
                                            },
                                            "{scope_name}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                div {
                    "data-vmux-shortcut-overlay": "",
                    class: "max-h-[60vh] overflow-y-auto p-5",
                    if filtered.is_empty() {
                        div { class: "flex items-center justify-center py-10 text-ui-sm text-muted-foreground",
                            "{resolved_empty}"
                        }
                    } else {
                        div { class: "grid grid-cols-1 gap-5 sm:grid-cols-2",
                            for group in filtered {
                                section {
                                    key: "{group.scope}",
                                    aria_label: "{group.scope}",
                                    "data-vmux-shortcut-group": "{group.scope}",
                                    class: "flex flex-col gap-2",
                                    h3 { class: "text-ui-xs font-semibold tracking-wide text-muted-foreground uppercase",
                                        "{group.scope}"
                                    }
                                    ul { class: "divide-y divide-border-subtle/70 rounded-lg border border-border-subtle bg-card/50",
                                        for entry in group.entries {
                                            li {
                                                key: "{entry.id}",
                                                class: "flex items-center justify-between gap-3 px-3 py-2",
                                                div { class: "min-w-0 flex-1",
                                                    div { class: "truncate text-ui-xs font-medium text-foreground",
                                                        "{entry.label}"
                                                    }
                                                    if !entry.description.is_empty() {
                                                        div { class: "truncate text-ui-xxs text-muted-foreground",
                                                            "{entry.description}"
                                                        }
                                                    }
                                                }
                                                KeySequence { keys: entry.keys }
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

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    fn sample_groups() -> Vec<ShortcutGroup> {
        vec![
            ShortcutGroup {
                scope: "Global".into(),
                entries: vec![
                    ShortcutEntry {
                        id: "palette".into(),
                        label: "Command Palette".into(),
                        description: "Open quick switcher".into(),
                        keys: vec!["⌘".into(), "K".into()],
                        keywords: vec!["search".into()],
                    },
                    ShortcutEntry {
                        id: "shortcuts".into(),
                        label: "Keyboard Shortcuts".into(),
                        description: String::new(),
                        keys: vec!["⌘".into(), "/".into()],
                        keywords: vec!["help".into()],
                    },
                ],
            },
            ShortcutGroup {
                scope: "Git".into(),
                entries: vec![ShortcutEntry {
                    id: "stage".into(),
                    label: "Stage Hunk".into(),
                    description: "Stage selected diff hunk".into(),
                    keys: vec!["S".into()],
                    keywords: vec!["diff".into()],
                }],
            },
        ]
    }

    #[component]
    fn FilteredOverlayFixture(query: String, active_scope: Option<String>) -> Element {
        rsx! {
            ShortcutOverlay {
                open: true,
                groups: sample_groups(),
                query,
                active_scope,
                on_query_change: Some(EventHandler::new(|_| {})),
                on_scope_change: Some(EventHandler::new(|_| {})),
                on_close: EventHandler::new(|_| {}),
            }
        }
    }

    #[test]
    fn shortcut_filter_matches_label_keywords_and_scope() {
        let mut by_keyword = VirtualDom::new_with_props(
            FilteredOverlayFixture,
            FilteredOverlayFixtureProps {
                query: "diff".into(),
                active_scope: None,
            },
        );
        by_keyword.rebuild_in_place();
        let html = dioxus_ssr::render(&by_keyword);
        assert!(html.contains("data-vmux-shortcut-group=\"Git\""), "{html}");
        assert!(
            !html.contains("data-vmux-shortcut-group=\"Global\""),
            "{html}"
        );
        assert!(html.contains("Stage Hunk"), "{html}");

        let mut by_scope = VirtualDom::new_with_props(
            FilteredOverlayFixture,
            FilteredOverlayFixtureProps {
                query: String::new(),
                active_scope: Some("global".into()),
            },
        );
        by_scope.rebuild_in_place();
        let html = dioxus_ssr::render(&by_scope);
        assert!(
            html.contains("data-vmux-shortcut-group=\"Global\""),
            "{html}"
        );
        assert!(!html.contains("data-vmux-shortcut-group=\"Git\""), "{html}");
        assert!(html.contains("Command Palette"), "{html}");
        assert!(html.contains("Keyboard Shortcuts"), "{html}");
    }

    #[component]
    fn OverlayFixture() -> Element {
        rsx! {
            ShortcutOverlay {
                open: true,
                groups: sample_groups(),
                on_close: EventHandler::new(|_| {}),
            }
        }
    }

    #[test]
    fn shortcut_overlay_renders_dialog_groups_and_kbd_keycaps() {
        let mut dom = VirtualDom::new(OverlayFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"dialog\""), "{html}");
        assert!(html.contains("aria-modal=true"), "{html}");
        assert!(
            html.contains("data-vmux-shortcut-group=\"Global\""),
            "{html}"
        );
        assert!(html.contains("data-vmux-shortcut-group=\"Git\""), "{html}");
        assert!(html.contains("Command Palette"), "{html}");
        assert!(html.contains("<kbd"), "{html}");
    }
}
