#![allow(non_snake_case)]

use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::inspect::{TraceBoundary, TraceEntry};
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::property_grid::{PropertyEntry, PropertyGrid};
use vmux_ui::components::virtual_list::{VirtualList, VirtualListRow, VirtualScrollAlign};
use vmux_ui::format::ByteSizeFormat;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::{
    InspectorSelectTraceRequest, InspectorTraceClearRequest, InspectorTraceFilterRequest,
    InspectorTraceLoadMoreRequest, InspectorTraceToggleRequest, InspectorUiState,
};

const TRACE_ROW_HEIGHT: f64 = 36.0;

#[component]
pub(super) fn TimelineView(state: InspectorUiState) -> Element {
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

    let boundaries: [(Option<TraceBoundary>, &str); 7] = [
        (None, "inspector-trace-all"),
        (Some(TraceBoundary::UiToHost), "inspector-trace-ui-to-host"),
        (Some(TraceBoundary::HostToUi), "inspector-trace-host-to-ui"),
        (Some(TraceBoundary::EcsMessage), "inspector-trace-ecs"),
        (Some(TraceBoundary::ProcessJob), "inspector-trace-job"),
        (Some(TraceBoundary::ServiceIpc), "inspector-trace-service"),
        (
            Some(TraceBoundary::InspectorMutation),
            "inspector-trace-mutation",
        ),
    ];

    rsx! {
        div { class: "space-y-4",
            div { class: "flex flex-wrap items-center justify-between gap-2 rounded-xl bg-foreground/[0.025] p-3 text-xs",
                div { class: "flex flex-wrap items-center gap-2",
                    Button {
                        variant: if recording { ButtonVariant::Destructive } else { ButtonVariant::Primary },
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&InspectorTraceToggleRequest {
                                recording: !recording,
                            });
                        },
                        {translate(if recording { "inspector-trace-pause" } else { "inspector-trace-record" })}
                    }
                    Button {
                        variant: ButtonVariant::Secondary,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&InspectorTraceClearRequest);
                        },
                        {translate("inspector-trace-clear")}
                    }
                    Badge { class: "rounded-md bg-foreground/[0.05] px-2 py-1 font-mono text-[11px] text-muted-foreground",
                        "{state.trace.entries.len()} / {state.trace.total_recorded}"
                    }
                    if state.trace.dropped_count > 0 {
                        Badge { class: "rounded-md bg-warning/15 px-2 py-1 font-mono text-[10px] text-warning",
                            "-{state.trace.dropped_count}"
                        }
                    }
                }
                div { class: "flex flex-wrap items-center gap-1.5",
                    for (boundary, label_key) in boundaries {
                        {
                            let is_active = active_boundary == boundary;
                            let search_clone = search.clone();
                            rsx! {
                                Button {
                                    key: "{label_key}",
                                    variant: if is_active { ButtonVariant::Secondary } else { ButtonVariant::Ghost },
                                    size: ButtonSize::Xs,
                                    onclick: move |_| {
                                        let _ = send(&InspectorTraceFilterRequest {
                                            boundary,
                                            search: search_clone.clone(),
                                            entity: entity_filter,
                                            from_seq,
                                            to_seq,
                                        });
                                    },
                                    {translate(label_key)}
                                }
                            }
                        }
                    }
                }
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
                            let _ = send(&InspectorTraceFilterRequest {
                                boundary: active_boundary,
                                search: search.clone(),
                                entity: None,
                                from_seq: None,
                                to_seq: None,
                            });
                        },
                        {translate("inspector-clear-filter")}
                    }
                }
            }

            if state.trace.entries.is_empty() {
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
                let _ = send(&InspectorTraceLoadMoreRequest);
            },
            render_row: move |vrow: VirtualListRow| {
                let Some(entry) = entries.get(vrow.index) else {
                    return rsx! {};
                };
                rsx! {
                    TraceRow {
                        entry: entry.clone(),
                        selected: selected_trace_seq == Some(entry.sequence),
                    }
                }
            },
        }
    }
}

#[component]
fn TraceRow(entry: TraceEntry, selected: bool) -> Element {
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
                let _ = send(&InspectorSelectTraceRequest {
                    sequence: Some(seq),
                });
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
        value: ByteSizeFormat(entry.byte_size).text(),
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
            pre { class: "max-h-60 overflow-auto rounded-lg bg-foreground/[0.04] p-2.5 font-mono text-[11px] text-foreground",
                "{entry.summary}"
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
}
