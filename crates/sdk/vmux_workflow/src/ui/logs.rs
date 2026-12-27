use dioxus::prelude::*;
use vmux_ui::components::stream_log_viewer::{LogLevel, StreamLogLine, StreamLogViewer};
use vmux_ui::i18n::translate;

#[component]
pub(super) fn LogStream(logs: Vec<String>, streaming: bool) -> Element {
    let mut lines = Vec::with_capacity(logs.len());
    for (idx, line) in logs.into_iter().enumerate() {
        let upper = line.to_ascii_uppercase();
        let level = if upper.contains("ERROR") || upper.contains("FAIL") {
            LogLevel::Error
        } else if upper.contains("WARN") {
            LogLevel::Warn
        } else if upper.contains("DEBUG") {
            LogLevel::Debug
        } else if upper.contains("TRACE") {
            LogLevel::Trace
        } else {
            LogLevel::Info
        };
        lines.push(StreamLogLine {
            id: idx as u64,
            line_number: idx + 1,
            timestamp: String::new(),
            level,
            source: String::new(),
            message: line,
        });
    }
    rsx! {
        div { class: "space-y-2 rounded-xl bg-foreground/[0.03] p-3",
            span { class: "block text-[11px] font-medium uppercase tracking-wider text-muted-foreground",
                {translate("workflows-logs")}
            }
            StreamLogViewer {
                lines,
                follow_tail: true,
                streaming,
                viewport_height: 288.0,
                empty_label: translate("workflows-logs"),
            }
        }
    }
}
