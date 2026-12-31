use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::inspect::{TraceBoundary, TraceEntry};
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::collection_toolbar::{CollectionToolbar, FilterChip};
use vmux_ui::components::property_grid::{PropertyEntry, PropertyGrid};
use vmux_ui::components::segmented_control::{SegmentedControl, SegmentedControlItem};
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::format::ByteSizeFormat;
use vmux_ui::i18n::translate;

use super::callbacks::Callbacks;
use super::structured_payload::StructuredPayloadView;
use super::trace_stream::TraceStreamLog;
use crate::Snapshot;

const TRACE_ROW_HEIGHT: f64 = 36.0;

const TRACE_BOUNDARIES: [(TraceBoundary, &str, &str); 6] = [
    (
        TraceBoundary::UiToHost,
        "ui-to-host",
        "inspector-trace-ui-to-host",
    ),
    (
        TraceBoundary::HostToUi,
        "host-to-ui",
        "inspector-trace-host-to-ui",
    ),
    (TraceBoundary::EcsMessage, "ecs", "inspector-trace-ecs"),
    (TraceBoundary::ProcessJob, "job", "inspector-trace-job"),
    (
        TraceBoundary::ServiceIpc,
        "service",
        "inspector-trace-service",
    ),
    (
        TraceBoundary::InspectorMutation,
        "mutation",
        "inspector-trace-mutation",
    ),
];

#[component]
pub(super) fn TimelineView(state: Snapshot, callbacks: Callbacks) -> Element {
    let stream_mode = state.trace_stream_mode;
    let recording = state.trace.recording;
    let active_boundary = state.trace_boundary;
    let search = state.trace_search.clone();
    let entity_filter = state.trace_entity;
    let from_seq = state.trace_from_seq;
    let to_seq = state.trace_to_seq;
    let selected = state
        .selected_trace_seq
        .and_then(|seq| {
            state
                .trace
                .entries
                .iter()
                .find(|entry| entry.sequence == seq)
        })
        .cloned();

    let filters: Vec<FilterChip> = TRACE_BOUNDARIES
        .iter()
        .map(|(boundary, id, label_key)| FilterChip {
            id: (*id).to_string(),
            label: translate(label_key),
            active: active_boundary == Some(*boundary),
            count: None,
        })
        .collect();
    let search_for_toggle = search.clone();
    let active_mode = if stream_mode { "stream" } else { "entries" }.to_string();
    let on_trace_toggle = callbacks.on_trace_toggle;
    let on_trace_clear = callbacks.on_trace_clear;
    let on_trace_stream_mode = callbacks.on_trace_stream_mode;
    let on_trace_filter_search = callbacks.on_trace_filter;
    let on_trace_filter_toggle = callbacks.on_trace_filter;
    let on_trace_filter_clear = callbacks.on_trace_filter;
    let on_trace_filter_range = callbacks.on_trace_filter;

    let trailing = rsx! {
        Button {
            variant: if recording { ButtonVariant::Destructive } else { ButtonVariant::Primary },
            size: ButtonSize::Xs,
            onclick: move |_| {
                on_trace_toggle.call(!recording);
            },
            {translate(if recording { "inspector-trace-pause" } else { "inspector-trace-record" })}
        }
        Button {
            variant: ButtonVariant::Secondary,
            size: ButtonSize::Xs,
            onclick: move |_| {
                on_trace_clear.call(());
            },
            {translate("inspector-trace-clear")}
        }
        if state.trace.dropped_count > 0 {
            Badge { class: "rounded-md bg-warning/15 px-2 py-0.5 font-mono text-[10px] text-warning",
                "-{state.trace.dropped_count}"
            }
        }
        SegmentedControl {
            active: active_mode,
            items: vec![
                SegmentedControlItem {
                    id: "entries".into(),
                    label: translate("inspector-tab-timeline"),
                    icon: None,
                },
                SegmentedControlItem {
                    id: "stream".into(),
                    label: translate("common-output"),
                    icon: None,
                },
            ],
            onselect: move |next: String| {
                on_trace_stream_mode.call(next == "stream");
            },
        }
    };

    rsx! {
        div { class: "space-y-4",
            CollectionToolbar {
                class: "rounded-xl border border-border-subtle".to_string(),
                toolbar_label: translate("inspector-tab-timeline"),
                search_query: search.clone(),
                search_placeholder: translate("inspector-search"),
                on_search_change: move |next: String| {
                    on_trace_filter_search.call((
                        active_boundary,
                        next,
                        entity_filter,
                        from_seq,
                        to_seq,
                    ));
                },
                filters,
                on_toggle_filter: move |id: String| {
                    let clicked = TRACE_BOUNDARIES
                        .iter()
                        .find(|(_, chip_id, _)| *chip_id == id)
                        .map(|(boundary, _, _)| *boundary);
                    let next_boundary = if active_boundary == clicked {
                        None
                    } else {
                        clicked
                    };
                    on_trace_filter_toggle.call((
                        next_boundary,
                        search_for_toggle.clone(),
                        entity_filter,
                        from_seq,
                        to_seq,
                    ));
                },
                on_clear_filters: move |_| {
                    on_trace_filter_clear.call((None, String::new(), None, None, None));
                },
                visible_count: Some(state.trace.entries.len()),
                total_count: Some(state.trace.total_recorded as usize),
                trailing: Some(trailing),
            }

            if from_seq.is_some() || to_seq.is_some() || entity_filter.is_some() {
                div { class: "flex flex-wrap items-center justify-between gap-2 rounded-lg bg-foreground/[0.03] px-3 py-2 font-mono text-[11px] text-muted-foreground",
                    span {
                        "seq: {from_seq.unwrap_or(0)}..={to_seq.map(|v| v.to_string()).unwrap_or_else(|| \"live\".into())}"
                    }
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            on_trace_filter_range.call((
                                active_boundary,
                                search.clone(),
                                None,
                                None,
                                None,
                            ));
                        },
                        {translate("inspector-clear-filter")}
                    }
                }
            }

            if stream_mode {
                TraceStreamLog {
                    entries: state.trace.entries.clone(),
                    search_query: state.trace_search.clone(),
                    boundary: active_boundary,
                    entity_filter,
                    from_seq,
                    to_seq,
                    level_mask: state.trace_stream_level_mask,
                    follow_tail: !state.trace_stream_unfollow,
                    streaming: recording || state.trace_loading_more,
                    viewport_height: 544.0,
                    on_trace_filter: Some(callbacks.on_trace_filter),
                    on_trace_stream_level: Some(callbacks.on_trace_stream_level),
                    on_trace_stream_follow: Some(callbacks.on_trace_stream_follow),
                }
            } else if state.trace.entries.is_empty() {
                section { class: "rounded-xl bg-foreground/[0.025] p-6 text-xs text-muted-foreground",
                    {translate("inspector-trace-empty")}
                }
            } else {
                div { class: "grid gap-4 lg:grid-cols-[1.35fr_1fr]",
                    TraceVirtualList {
                        entries: state.trace.entries.clone(),
                        selected_trace_seq: state.selected_trace_seq,
                        has_more: state.trace_has_more,
                        loading_more: state.trace_loading_more,
                        viewport_height: 544.0,
                        on_select_trace: Some(callbacks.on_select_trace),
                        on_load_more: Some(callbacks.on_trace_load_more),
                    }
                    div { class: "rounded-xl bg-foreground/[0.025] p-4 text-xs",
                        if let Some(entry) = selected {
                            TraceDetailPanel { entry }
                        } else {
                            p { class: "text-muted-foreground",
                                {translate("inspector-trace-select-prompt")}
                            }
                        }
                    }
                }
            }
        }
    }
}

#[component]
fn TraceVirtualList(
    entries: Vec<TraceEntry>,
    selected_trace_seq: Option<u64>,
    has_more: bool,
    loading_more: bool,
    viewport_height: f64,
    #[props(default)] on_select_trace: Option<EventHandler<Option<u64>>>,
    #[props(default)] on_load_more: Option<EventHandler<()>>,
) -> Element {
    let item_count = entries.len();
    let pinned_indices = selected_trace_seq
        .and_then(|seq| entries.iter().position(|entry| entry.sequence == seq))
        .into_iter()
        .collect::<Vec<_>>();
    let empty = rsx! {
        div { class: "p-6 text-xs text-muted-foreground",
            {translate("inspector-trace-empty")}
        }
    };

    rsx! {
        VirtualList {
            item_count,
            item_height: TRACE_ROW_HEIGHT,
            viewport_height,
            overscan: 6,
            pinned_indices,
            scroll_align: VirtualScrollAlign::Auto,
            has_more,
            loading_more,
            skeleton_tail_count: 3,
            role: "list".to_string(),
            item_role: "listitem".to_string(),
            empty: Some(empty),
            class: "rounded-xl bg-foreground/[0.02]",
            on_load_more: move |_| {
                if let Some(handler) = on_load_more {
                    handler.call(());
                }
            },
            render_row: move |vrow: VirtualListRow| {
                let Some(entry) = entries.get(vrow.index) else {
                    return rsx! {};
                };
                rsx! {
                    TraceRow {
                        entry: entry.clone(),
                        selected: selected_trace_seq == Some(entry.sequence),
                        on_select_trace,
                    }
                }
            },
        }
    }
}

#[component]
fn TraceRow(
    entry: TraceEntry,
    selected: bool,
    on_select_trace: Option<EventHandler<Option<u64>>>,
) -> Element {
    let seq = entry.sequence;
    let boundary_label = match entry.boundary {
        TraceBoundary::UiToHost => "UI→Host",
        TraceBoundary::HostToUi => "Host→UI",
        TraceBoundary::EcsMessage => "ECS",
        TraceBoundary::ProcessJob => "Job",
        TraceBoundary::ServiceIpc => "Service",
        TraceBoundary::InspectorMutation => "Mutation",
    };
    let cls = if selected {
        "flex h-9 w-full cursor-pointer items-center justify-between gap-2 border-b border-border/50 bg-foreground/[0.08] px-3 text-left text-xs"
    } else {
        "flex h-9 w-full cursor-pointer items-center justify-between gap-2 border-b border-border/50 px-3 text-left text-xs hover:bg-foreground/[0.04]"
    };
    rsx! {
        button {
            r#type: "button",
            class: "{cls}",
            onclick: move |_| {
                if let Some(handler) = on_select_trace {
                    handler.call(Some(seq));
                }
            },
            div { class: "flex min-w-0 items-center gap-2",
                span { class: "font-mono text-[10px] text-muted-foreground", "#{entry.sequence}" }
                Badge { class: "rounded bg-foreground/[0.06] px-1.5 py-0.5 font-mono text-[10px] text-foreground",
                    "{boundary_label}"
                }
                span { class: "truncate font-mono text-[11px] font-medium text-foreground",
                    "{entry.short_name}"
                }
            }
            span { class: "shrink-0 truncate font-mono text-[10px] text-muted-foreground max-w-[14rem]",
                "{entry.summary}"
            }
        }
    }
}

#[component]
fn TraceDetailPanel(entry: TraceEntry) -> Element {
    let mut properties = vec![
        PropertyEntry {
            key: "type".into(),
            label: "Type".into(),
            value: entry.type_name.clone(),
            monospace: true,
        },
        PropertyEntry {
            key: "flow".into(),
            label: "Flow".into(),
            value: format!("{} → {}", entry.producer, entry.consumer),
            monospace: true,
        },
    ];
    if let Some(entity) = entry.entity {
        properties.push(PropertyEntry {
            key: "entity".into(),
            label: "Entity".into(),
            value: entity.to_string(),
            monospace: true,
        });
    }
    if let Some(corr) = entry.correlation_id {
        properties.push(PropertyEntry {
            key: "correlation".into(),
            label: "Correlation".into(),
            value: corr.to_string(),
            monospace: true,
        });
    }
    properties.push(PropertyEntry {
        key: "bytes".into(),
        label: "Bytes".into(),
        value: ByteSizeFormat(entry.byte_size).to_string(),
        monospace: true,
    });
    rsx! {
        div { class: "space-y-3",
            div { class: "flex items-center justify-between gap-2",
                p { class: "font-mono text-xs font-semibold text-foreground",
                    "#{entry.sequence} · {entry.short_name}"
                }
                if entry.redacted {
                    Badge { class: "rounded bg-warning/15 px-1.5 py-0.5 text-[10px] text-warning",
                        {translate("inspector-redacted")}
                    }
                }
            }
            PropertyGrid { entries: properties }
            StructuredPayloadView {
                json: entry.summary,
                root_label: entry.short_name,
                default_expanded_depth: 2,
                max_height_class: "max-h-60".to_string(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[test]
    fn trace_virtual_list_bounds_dom_for_ten_thousand_entries_with_pinned_row_and_skeletons() {
        let entries: Vec<TraceEntry> = (0..10_000_u64)
            .map(|seq| TraceEntry {
                sequence: seq + 1,
                timestamp_ms: 1_700_000_000_000 + seq as i64,
                boundary: TraceBoundary::EcsMessage,
                type_name: format!("vmux::Event{seq}"),
                short_name: format!("Event{seq}"),
                producer: "host".into(),
                consumer: "ui".into(),
                entity: Some(seq),
                correlation_id: None,
                byte_size: 64,
                summary: format!("payload-{seq}"),
                redacted: false,
            })
            .collect();
        let mut dom = VirtualDom::new_with_props(
            TraceVirtualList,
            TraceVirtualListProps {
                entries,
                selected_trace_seq: Some(5_001),
                has_more: true,
                loading_more: true,
                viewport_height: 360.0,
                on_select_trace: None,
                on_load_more: None,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);

        let mounted_rows = html.matches("data-vmux-virtual-index=").count();
        assert!(html.contains("data-vmux-virtual-list"), "{html}");
        assert!(html.contains("data-vmux-virtual-total=\"10000\""), "{html}");
        assert!(
            mounted_rows > 0 && mounted_rows <= 24,
            "expected O(viewport + overscan) mounted rows for 10k trace entries, got {mounted_rows}"
        );
        assert!(html.contains("data-vmux-virtual-pinned=\"true\""), "{html}");
        assert!(html.contains("Event5000"), "{html}");
        assert!(html.contains("data-vmux-virtual-skeleton"), "{html}");
        assert!(!html.contains("Loading"), "{html}");
    }

    #[test]
    fn trace_detail_panel_dogfoods_structured_data_viewer() {
        let entry = TraceEntry {
            sequence: 42,
            timestamp_ms: 43_210_125,
            boundary: TraceBoundary::InspectorMutation,
            type_name: "vmux::MutateComponent".into(),
            short_name: "MutateComponent".into(),
            producer: "ui".into(),
            consumer: "host".into(),
            entity: Some(7),
            correlation_id: Some(9),
            byte_size: 128,
            summary: r#"{"entity":7,"field":"active","next":true}"#.into(),
            redacted: false,
        };
        let mut detail_dom =
            VirtualDom::new_with_props(TraceDetailPanel, TraceDetailPanelProps { entry });
        detail_dom.rebuild_in_place();
        let detail_html = dioxus_ssr::render(&detail_dom);
        assert!(
            detail_html.contains("data-vmux-structured-data"),
            "{detail_html}"
        );
        assert!(
            detail_html.contains("MutateComponent.field"),
            "{detail_html}"
        );
    }
}
