#![allow(non_snake_case)]

use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_ui::components::log_viewer::{LogEntry, LogLevel, LogViewer};
use vmux_ui::i18n::translate;

#[component]
pub(super) fn LogStream(logs: Vec<String>) -> Element {
    let entries: Vec<LogEntry> = logs
        .into_iter()
        .enumerate()
        .map(|(idx, line)| {
            let upper = line.to_ascii_uppercase();
            let level = if upper.contains("ERROR") || upper.contains("FAIL") {
                LogLevel::Error
            } else if upper.contains("WARN") {
                LogLevel::Warn
            } else if upper.contains("DEBUG") {
                LogLevel::Debug
            } else {
                LogLevel::Info
            };
            LogEntry {
                line: idx + 1,
                timestamp: String::new(),
                level,
                message: line,
            }
        })
        .collect();
    rsx! {
        div { class: "space-y-2 rounded-xl bg-foreground/[0.03] p-3",
            span { class: "block text-[11px] font-medium uppercase tracking-wider text-muted-foreground",
                {translate("workflows-logs")}
            }
            LogViewer {
                entries,
                follow_tail: true,
                viewport_height: 288.0,
            }
        }
    }
}
