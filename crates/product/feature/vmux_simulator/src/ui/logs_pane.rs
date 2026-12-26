use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::{LogLevel, StreamLogLine, StreamLogViewer};

use crate::event::{
    SimulatorLogsClearRequest, SimulatorLogsFilterRequest, SimulatorLogsRefreshRequest,
    SimulatorToggleLogsRequest,
};

#[component]
pub(super) fn SimulatorLogsPane(filter: String, lines: Vec<String>) -> Element {
    let entries = SimulatorLogLines::from(lines).0;

    rsx! {
        div { class: "flex h-full min-h-0 w-full flex-col bg-surface-elevated text-foreground",
            div { class: "flex shrink-0 items-center justify-between gap-2 border-b border-border px-3 py-2",
                span { class: "text-xs font-semibold tracking-tight",
                    {translate("simulator-logs-title")}
                }
                div { class: "flex items-center gap-1",
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&SimulatorLogsRefreshRequest);
                        },
                        {translate("simulator-logs-refresh")}
                    }
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&SimulatorLogsClearRequest);
                        },
                        {translate("simulator-logs-clear")}
                    }
                    Button {
                        variant: ButtonVariant::Ghost,
                        size: ButtonSize::Xs,
                        onclick: move |_| {
                            let _ = send(&SimulatorToggleLogsRequest);
                        },
                        "×"
                    }
                }
            }
            div { class: "min-h-0 flex-1 p-2",
                StreamLogViewer {
                    lines: entries,
                    search_query: filter,
                    search_placeholder: translate("simulator-logs-filter-placeholder"),
                    on_search_change: Some(EventHandler::new(move |query| {
                        let _ = send(&SimulatorLogsFilterRequest { query });
                    })),
                    follow_tail: true,
                    viewport_height: 760.0,
                    class: "h-full".to_string(),
                }
            }
        }
    }
}

struct SimulatorLogLines(Vec<StreamLogLine>);

impl From<Vec<String>> for SimulatorLogLines {
    fn from(lines: Vec<String>) -> Self {
        let mut parsed = Vec::with_capacity(lines.len());
        for (idx, line) in lines.into_iter().enumerate() {
            let upper = line.to_ascii_uppercase();
            let level = if upper.contains("ERROR") || upper.contains("FAULT") {
                LogLevel::Error
            } else if upper.contains("WARN") {
                LogLevel::Warn
            } else if upper.contains("DEBUG") {
                LogLevel::Debug
            } else {
                LogLevel::Info
            };
            parsed.push(StreamLogLine {
                id: (idx + 1) as u64,
                line_number: idx + 1,
                timestamp: String::new(),
                level,
                source: String::new(),
                message: line,
            });
        }
        Self(parsed)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn classifies_simulator_log_lines_for_stream_viewer() {
        let parsed = SimulatorLogLines::from(vec![
            "FAULT: crash in SpringBoard".into(),
            "warn: slow frame".into(),
            "debug: touch down".into(),
            "boot complete".into(),
        ])
        .0;
        assert_eq!(parsed.len(), 4);
        assert_eq!(parsed[0].level, LogLevel::Error);
        assert_eq!(parsed[1].level, LogLevel::Warn);
        assert_eq!(parsed[2].level, LogLevel::Debug);
        assert_eq!(parsed[3].level, LogLevel::Info);
        assert_eq!(parsed[3].line_number, 4);
    }
}
