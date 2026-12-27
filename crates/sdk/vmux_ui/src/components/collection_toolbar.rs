use crate::cn::cn;
use crate::components::badge::{Badge, BadgeSize, BadgeTone};
use crate::components::button::{Button, ButtonSize, ButtonVariant};
use crate::components::input::{Input, InputGroup, InputSize};
use crate::i18n::translate;
use crate::icon::{LineIcon, LineIconView};
#[cfg(feature = "tui")]
use crate::primitives::{Column, Row, Text, TextInput};
#[cfg(feature = "tui")]
use crate::surface::{
    Renderer, SurfaceBorder, SurfaceInsets, SurfaceJustify, SurfaceRole, SurfaceSize,
    SurfaceTextChange, use_renderer,
};
use dioxus::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FilterChip {
    pub id: String,
    pub label: String,
    pub active: bool,
    pub count: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SortOption {
    pub id: String,
    pub label: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BulkActionItem {
    pub id: String,
    pub label: String,
    pub destructive: bool,
    pub disabled: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CollectionSummary {
    pub visible: usize,
    pub total: usize,
    pub selected: usize,
}

impl CollectionSummary {
    pub fn badge_text(self) -> String {
        if self.total > 0 && self.visible != self.total {
            format!("{} / {}", self.visible, self.total)
        } else {
            self.total.to_string()
        }
    }

    pub fn has_selection(self) -> bool {
        self.selected > 0
    }
}

#[component]
pub fn CollectionToolbar(
    #[props(default)] search_query: String,
    #[props(default)] search_placeholder: String,
    #[props(default)] on_search_change: Option<EventHandler<String>>,
    #[props(default)] filters: Vec<FilterChip>,
    #[props(default)] on_toggle_filter: Option<EventHandler<String>>,
    #[props(default)] on_clear_filters: Option<EventHandler<()>>,
    #[props(default)] sort_options: Vec<SortOption>,
    #[props(default)] active_sort: String,
    #[props(default)] sort_label: String,
    #[props(default)] on_sort_change: Option<EventHandler<String>>,
    #[props(default)] bulk_actions: Vec<BulkActionItem>,
    #[props(default)] selected_count: usize,
    #[props(default)] on_bulk_action: Option<EventHandler<String>>,
    #[props(default)] on_clear_selection: Option<EventHandler<()>>,
    #[props(default)] visible_count: Option<usize>,
    #[props(default)] total_count: Option<usize>,
    #[props(default)] trailing: Option<Element>,
    #[props(default)] toolbar_label: String,
    #[props(default)] class: String,
) -> Element {
    let resolved_placeholder = if search_placeholder.is_empty() {
        translate("command-search")
    } else {
        search_placeholder
    };
    let resolved_sort_label = if sort_label.is_empty() {
        translate("common-select")
    } else {
        sort_label
    };
    let resolved_toolbar_label = if toolbar_label.is_empty() {
        translate("common-filter")
    } else {
        toolbar_label
    };
    let has_active_filter = filters.iter().any(|chip| chip.active);
    let summary = match (visible_count, total_count) {
        (Some(visible), Some(total)) => Some(CollectionSummary {
            visible,
            total,
            selected: selected_count,
        }),
        (Some(visible), None) => Some(CollectionSummary {
            visible,
            total: visible,
            selected: selected_count,
        }),
        (None, Some(total)) => Some(CollectionSummary {
            visible: total,
            total,
            selected: selected_count,
        }),
        (None, None) => None,
    };

    #[cfg(feature = "tui")]
    if use_renderer() == Renderer::Tui {
        return rsx! {
            TuiCollectionToolbar {
                toolbar_label: resolved_toolbar_label,
                search_query,
                search_placeholder: resolved_placeholder,
                on_search_change,
                filters,
                on_toggle_filter,
                on_clear_filters,
                summary,
                trailing,
            }
        };
    }

    rsx! {
        div {
            role: "toolbar",
            aria_label: "{resolved_toolbar_label}",
            "data-vmux-collection-toolbar": "",
            class: cn([
                "flex flex-col gap-2 border-b border-border-subtle bg-card/60 px-3 py-2",
                class.as_str(),
            ]),
            div { class: "flex flex-wrap items-center gap-2",
                if let Some(search_handler) = on_search_change {
                    div { class: "min-w-44 flex-1",
                        InputGroup {
                            size: InputSize::Sm,
                            leading: rsx! {
                                span { class: "pl-2 text-muted-foreground",
                                    LineIconView { icon: LineIcon::Search, class: "size-3.5".to_string() }
                                }
                            },
                            trailing: rsx! {
                                if !search_query.is_empty() {
                                    button {
                                        r#type: "button",
                                        aria_label: translate("common-close"),
                                        "data-vmux-collection-search-clear": "",
                                        class: "mr-1 flex size-5 cursor-pointer items-center justify-center rounded text-muted-foreground hover:bg-surface-hover hover:text-foreground",
                                        onclick: move |_| search_handler.call(String::new()),
                                        LineIconView { icon: LineIcon::X, class: "size-3".to_string() }
                                    }
                                }
                            },
                            Input {
                                size: InputSize::Sm,
                                r#type: "search",
                                value: "{search_query}",
                                placeholder: "{resolved_placeholder}",
                                aria_label: "{resolved_placeholder}",
                                oninput: move |event: FormEvent| search_handler.call(event.value()),
                            }
                        }
                    }
                }
                if !sort_options.is_empty() {
                    select {
                        aria_label: "{resolved_sort_label}",
                        "data-vmux-collection-sort": "",
                        value: "{active_sort}",
                        class: "h-7 cursor-pointer rounded-md border border-control-border bg-control-bg px-2 text-ui-xs text-foreground shadow-xs transition-colors hover:border-control-border-hover focus:border-control-border-focus focus:outline-none",
                        onchange: move |event: FormEvent| {
                            if let Some(handler) = on_sort_change {
                                handler.call(event.value());
                            }
                        },
                        for option in sort_options {
                            option {
                                key: "{option.id}",
                                value: "{option.id}",
                                selected: option.id == active_sort,
                                "{option.label}"
                            }
                        }
                    }
                }
                if let Some(counts) = summary {
                    Badge {
                        tone: BadgeTone::Neutral,
                        size: BadgeSize::Xs,
                        "data-vmux-collection-count": "",
                        "{counts.badge_text()}"
                    }
                }
                if let Some(trailing_el) = trailing {
                    div { class: "flex shrink-0 items-center gap-1.5", {trailing_el} }
                }
            }
            if !filters.is_empty() {
                div {
                    role: "group",
                    aria_label: translate("common-filter"),
                    "data-vmux-collection-filters": "",
                    class: "flex flex-wrap items-center gap-1.5",
                    for chip in filters {
                        {
                            let chip_id = chip.id.clone();
                            let chip_class = if chip.active {
                                "inline-flex h-6 cursor-pointer items-center gap-1.5 rounded-full bg-primary-subtle px-2.5 text-ui-xs font-medium text-primary ring-1 ring-inset ring-primary-border transition-colors"
                            } else {
                                "inline-flex h-6 cursor-pointer items-center gap-1.5 rounded-full bg-surface-subtle px-2.5 text-ui-xs font-medium text-muted-foreground ring-1 ring-inset ring-border transition-colors hover:bg-surface-hover hover:text-foreground"
                            };
                            rsx! {
                                button {
                                    key: "{chip.id}",
                                    r#type: "button",
                                    aria_pressed: chip.active,
                                    "data-vmux-filter-chip": "{chip.id}",
                                    "data-active": if chip.active { "true" } else { "false" },
                                    class: chip_class,
                                    onclick: move |_| {
                                        if let Some(handler) = on_toggle_filter {
                                            handler.call(chip_id.clone());
                                        }
                                    },
                                    span { "{chip.label}" }
                                    if let Some(count) = chip.count {
                                        span { class: "text-ui-xxs tabular-nums opacity-75", "{count}" }
                                    }
                                }
                            }
                        }
                    }
                    if has_active_filter {
                        if let Some(clear_handler) = on_clear_filters {
                            button {
                                r#type: "button",
                                "data-vmux-collection-clear-filters": "",
                                class: "cursor-pointer rounded-md px-2 py-0.5 text-ui-xs text-muted-foreground transition-colors hover:bg-surface-hover hover:text-foreground",
                                onclick: move |_| clear_handler.call(()),
                                {translate("common-reset")}
                            }
                        }
                    }
                }
            }
            if selected_count > 0 && !bulk_actions.is_empty() {
                div {
                    role: "region",
                    aria_live: "polite",
                    "data-vmux-bulk-bar": "",
                    class: "flex flex-wrap items-center justify-between gap-2 rounded-lg border border-primary-border bg-primary-subtle px-2.5 py-1.5",
                    div { class: "flex items-center gap-2",
                        Badge {
                            tone: BadgeTone::Primary,
                            size: BadgeSize::Xs,
                            "data-vmux-bulk-count": "",
                            "{selected_count}"
                        }
                        div { class: "flex flex-wrap items-center gap-1.5",
                            for action in bulk_actions {
                                {
                                    let action_id = action.id.clone();
                                    let variant = if action.destructive {
                                        ButtonVariant::Destructive
                                    } else {
                                        ButtonVariant::Secondary
                                    };
                                    rsx! {
                                        Button {
                                            key: "{action.id}",
                                            size: ButtonSize::Xs,
                                            variant,
                                            disabled: action.disabled,
                                            onclick: move |_| {
                                                if let Some(handler) = on_bulk_action {
                                                    handler.call(action_id.clone());
                                                }
                                            },
                                            "{action.label}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                    if let Some(clear_sel) = on_clear_selection {
                        Button {
                            size: ButtonSize::Xs,
                            variant: ButtonVariant::Ghost,
                            onclick: move |_| clear_sel.call(()),
                            {translate("common-close")}
                        }
                    }
                }
            }
        }
    }
}

#[cfg(feature = "tui")]
#[component]
fn TuiCollectionToolbar(
    toolbar_label: String,
    search_query: String,
    search_placeholder: String,
    on_search_change: Option<EventHandler<String>>,
    filters: Vec<FilterChip>,
    on_toggle_filter: Option<EventHandler<String>>,
    on_clear_filters: Option<EventHandler<()>>,
    summary: Option<CollectionSummary>,
    trailing: Option<Element>,
) -> Element {
    let has_active_filter = filters.iter().any(|chip| chip.active);
    rsx! {
        Column {
            width: SurfaceSize::Fill,
            role: SurfaceRole::Header,
            border: SurfaceBorder::Single,
            padding: SurfaceInsets::from((1, 0)),
            Row {
                width: SurfaceSize::Fill,
                gap: 1,
                justify: SurfaceJustify::SpaceBetween,
                Text {
                    text: toolbar_label,
                    bold: true,
                }
                if let Some(search_handler) = on_search_change {
                    TextInput {
                        id: Some("collection-toolbar-search".to_string()),
                        value: search_query,
                        placeholder: search_placeholder,
                        flex_grow: 1.0,
                        on_change: move |change: SurfaceTextChange| {
                            search_handler.call(change.value);
                        },
                    }
                }
                if let Some(counts) = summary {
                    Badge {
                        tone: Some(BadgeTone::Neutral),
                        "{counts.badge_text()}"
                    }
                }
                if let Some(trailing_el) = trailing {
                    Row {
                        gap: 1,
                        {trailing_el}
                    }
                }
            }
            if !filters.is_empty() {
                Row {
                    gap: 1,
                    for chip in filters {
                        {
                            let chip_id = chip.id.clone();
                            let label = match chip.count {
                                Some(count) => format!("{} ({count})", chip.label),
                                None => chip.label,
                            };
                            rsx! {
                                Button {
                                    key: "{chip.id}",
                                    variant: if chip.active {
                                        ButtonVariant::Primary
                                    } else {
                                        ButtonVariant::Ghost
                                    },
                                    active: chip.active,
                                    on_press: move |()| {
                                        if let Some(handler) = on_toggle_filter {
                                            handler.call(chip_id.clone());
                                        }
                                    },
                                    "{label}"
                                }
                            }
                        }
                    }
                    if has_active_filter {
                        if let Some(clear_handler) = on_clear_filters {
                            Button {
                                variant: ButtonVariant::Ghost,
                                on_press: move |()| clear_handler.call(()),
                                {translate("common-reset")}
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
    use dioxus::core::{Event, Mutation, VirtualDom};
    use dioxus_html::{EventData, SerializedHtmlEventConverter, SerializedMouseData};

    #[test]
    fn collection_summary_formats_filtered_and_total_counts() {
        assert_eq!(
            CollectionSummary {
                visible: 4,
                total: 12,
                selected: 2,
            }
            .badge_text(),
            "4 / 12"
        );
        assert_eq!(
            CollectionSummary {
                visible: 12,
                total: 12,
                selected: 0,
            }
            .badge_text(),
            "12"
        );
        assert!(
            CollectionSummary {
                visible: 1,
                total: 1,
                selected: 1,
            }
            .has_selection()
        );
    }

    #[component]
    fn ToolbarFixture() -> Element {
        rsx! {
            CollectionToolbar {
                search_query: "build".to_string(),
                on_search_change: EventHandler::new(|_| {}),
                filters: vec![
                    FilterChip {
                        id: "open".into(),
                        label: "Open".into(),
                        active: true,
                        count: Some(5),
                    },
                    FilterChip {
                        id: "archived".into(),
                        label: "Archived".into(),
                        active: false,
                        count: Some(2),
                    },
                ],
                on_toggle_filter: EventHandler::new(|_| {}),
                on_clear_filters: EventHandler::new(|_| {}),
                sort_options: vec![
                    SortOption {
                        id: "updated".into(),
                        label: "Updated".into(),
                    },
                    SortOption {
                        id: "name".into(),
                        label: "Name".into(),
                    },
                ],
                active_sort: "updated".to_string(),
                on_sort_change: EventHandler::new(|_| {}),
                bulk_actions: vec![
                    BulkActionItem {
                        id: "archive".into(),
                        label: "Archive".into(),
                        destructive: false,
                        disabled: false,
                    },
                    BulkActionItem {
                        id: "delete".into(),
                        label: "Delete".into(),
                        destructive: true,
                        disabled: false,
                    },
                ],
                selected_count: 3,
                on_bulk_action: EventHandler::new(|_| {}),
                on_clear_selection: EventHandler::new(|_| {}),
                visible_count: Some(5),
                total_count: Some(12),
            }
        }
    }

    #[test]
    fn collection_toolbar_renders_search_chips_sort_count_and_bulk_bar() {
        let mut dom = VirtualDom::new(ToolbarFixture);
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("role=\"toolbar\""), "{html}");
        assert!(html.contains("data-vmux-filter-chip=\"open\""), "{html}");
        assert!(html.contains("aria-pressed=true"), "{html}");
        assert!(html.contains("data-vmux-collection-sort"), "{html}");
        assert!(html.contains("5 / 12"), "{html}");
        assert!(html.contains("data-vmux-bulk-bar"), "{html}");
        assert!(html.contains("Archive"), "{html}");
        assert!(html.contains("Delete"), "{html}");
    }

    #[component]
    fn InteractiveToolbarFixture() -> Element {
        let mut toggled_filter = use_signal(String::new);
        let mut cleared_filters = use_signal(|| 0usize);
        rsx! {
            CollectionToolbar {
                filters: vec![
                    FilterChip {
                        id: "open".into(),
                        label: "Open".into(),
                        active: true,
                        count: Some(5),
                    },
                ],
                on_toggle_filter: move |id| toggled_filter.set(id),
                on_clear_filters: move |_| cleared_filters.set(cleared_filters() + 1),
            }
            div { "filter={toggled_filter} cleared={cleared_filters}" }
        }
    }

    #[test]
    fn collection_toolbar_filter_and_clear_callbacks_fire() {
        dioxus_html::set_event_converter(Box::new(SerializedHtmlEventConverter));
        let mut dom = VirtualDom::new(InteractiveToolbarFixture);
        let rendered = dom.rebuild_to_vec();
        let click_ids: Vec<_> = rendered
            .edits
            .iter()
            .filter_map(|edit| match edit {
                Mutation::NewEventListener { name, id } if *name == "click" => Some(*id),
                _ => None,
            })
            .collect();
        assert_eq!(
            click_ids.len(),
            2,
            "expected filter chip and clear filters buttons"
        );
        let click = || {
            Event::new(
                EventData::Mouse(SerializedMouseData::default()).into_any(),
                true,
            )
        };
        dom.runtime().handle_event("click", click(), click_ids[0]);
        dom.runtime().handle_event("click", click(), click_ids[1]);
        dom.render_immediate_to_vec();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("filter=open cleared=1"), "{html}");
    }
}
