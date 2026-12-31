use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_api::inspect::{TraceBoundary, TraceEntry};
use vmux_ui::components::stream_log_viewer::{LogLevel, StreamLogLine, StreamLogViewer};
use vmux_ui::i18n::translate;

const LEVEL_BITS: [(LogLevel, u8); 5] = [
    (LogLevel::Trace, 1 << 0),
    (LogLevel::Debug, 1 << 1),
    (LogLevel::Info, 1 << 2),
    (LogLevel::Warn, 1 << 3),
    (LogLevel::Error, 1 << 4),
];

#[component]
pub(super) fn TraceStreamLog(
    entries: Vec<TraceEntry>,
    search_query: String,
    boundary: Option<TraceBoundary>,
    entity_filter: Option<u64>,
    from_seq: Option<u64>,
    to_seq: Option<u64>,
    level_mask: u8,
    follow_tail: bool,
    streaming: bool,
    viewport_height: f64,
    #[props(default)] on_trace_filter: Option<
        EventHandler<(
            Option<TraceBoundary>,
            String,
            Option<u64>,
            Option<u64>,
            Option<u64>,
        )>,
    >,
    #[props(default)] on_trace_stream_level: Option<EventHandler<u8>>,
    #[props(default)] on_trace_stream_follow: Option<EventHandler<bool>>,
) -> Element {
    let mut lines = Vec::with_capacity(entries.len());
    for entry in &entries {
        let total_ms = entry.timestamp_ms.rem_euclid(86_400_000);
        let hours = total_ms / 3_600_000;
        let minutes = (total_ms % 3_600_000) / 60_000;
        let seconds = (total_ms % 60_000) / 1_000;
        let millis = total_ms % 1_000;
        let level = match entry.boundary {
            TraceBoundary::InspectorMutation => LogLevel::Warn,
            TraceBoundary::ProcessJob | TraceBoundary::ServiceIpc => LogLevel::Info,
            TraceBoundary::UiToHost | TraceBoundary::HostToUi => LogLevel::Debug,
            TraceBoundary::EcsMessage => LogLevel::Trace,
        };
        lines.push(StreamLogLine {
            id: entry.sequence,
            line_number: entry.sequence as usize,
            timestamp: format!("{hours:02}:{minutes:02}:{seconds:02}.{millis:03}"),
            level,
            source: format!("{}→{}", entry.producer, entry.consumer),
            message: format!("{} · {}", entry.short_name, entry.summary),
        });
    }
    let enabled_levels = if level_mask == 0 {
        Vec::new()
    } else {
        LEVEL_BITS
            .into_iter()
            .filter(|(_, bit)| (level_mask & *bit) != 0)
            .map(|(level, _)| level)
            .collect()
    };

    rsx! {
        StreamLogViewer {
            lines,
            search_query,
            search_placeholder: translate("inspector-search"),
            on_search_change: move |next| {
                if let Some(handler) = on_trace_filter {
                    handler.call((boundary, next, entity_filter, from_seq, to_seq));
                }
            },
            enabled_levels,
            on_toggle_level: move |level| {
                let bit = match level {
                    LogLevel::Trace => 1 << 0,
                    LogLevel::Debug => 1 << 1,
                    LogLevel::Info => 1 << 2,
                    LogLevel::Warn => 1 << 3,
                    LogLevel::Error => 1 << 4,
                };
                if let Some(handler) = on_trace_stream_level {
                    handler.call(bit);
                }
            },
            follow_tail,
            on_toggle_follow: move |next| {
                if let Some(handler) = on_trace_stream_follow {
                    handler.call(next);
                }
            },
            on_jump_to_bottom: move |_| {
                if let Some(handler) = on_trace_stream_follow {
                    handler.call(true);
                }
            },
            streaming,
            viewport_height,
            empty_label: translate("inspector-trace-empty"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use dioxus::core::VirtualDom;

    #[test]
    fn trace_stream_log_maps_trace_entries_and_highlights_search_matches() {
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
        let mut dom = VirtualDom::new_with_props(
            TraceStreamLog,
            TraceStreamLogProps {
                entries: vec![entry],
                search_query: "active".into(),
                boundary: None,
                entity_filter: None,
                from_seq: None,
                to_seq: None,
                level_mask: 0,
                follow_tail: true,
                streaming: true,
                viewport_height: 260.0,
                on_trace_filter: None,
                on_trace_stream_level: None,
                on_trace_stream_follow: None,
            },
        );
        dom.rebuild_in_place();
        let html = dioxus_ssr::render(&dom);
        assert!(html.contains("data-vmux-stream-log-viewer"), "{html}");
        assert!(html.contains("role=\"log\""), "{html}");
        assert!(html.contains("ui→host"), "{html}");
        assert!(html.contains("<mark"), "{html}");
    }
}
