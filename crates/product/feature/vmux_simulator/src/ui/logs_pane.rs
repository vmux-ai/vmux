use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::log_viewer::{LogEntry, LogLevel, LogViewer};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::event::{
    SimulatorLogsClearRequest, SimulatorLogsFilterRequest, SimulatorLogsRefreshRequest,
    SimulatorToggleLogsRequest,
};

#[component]
pub(super) fn SimulatorLogsPane(filter: String, lines: Vec<String>) -> Element {
    let entries: Vec<LogEntry> = lines
        .into_iter()
        .enumerate()
        .map(|(idx, line)| {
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
            LogEntry {
                line: idx + 1,
                timestamp: String::new(),
                level,
                message: line,
            }
        })
        .collect();
    rsx! {
        aside { class: "flex h-full w-80 shrink-0 flex-col border-l border-border bg-surface-elevated text-foreground sm:w-[30rem]",
            div { class: "flex items-center justify-between gap-2 border-b border-border px-3 py-2",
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
            div { class: "border-b border-border px-3 py-2",
                Input {
                    value: filter.clone(),
                    size: InputSize::Sm,
                    placeholder: translate("simulator-logs-filter-placeholder"),
                    oninput: move |event: FormEvent| {
                        let _ = send(&SimulatorLogsFilterRequest {
                            query: event.value(),
                        });
                    },
                }
            }
            div { class: "min-h-0 flex-1 p-2",
                LogViewer {
                    entries,
                    filter,
                    follow_tail: true,
                    viewport_height: 760.0,
                    class: "h-full".to_string(),
                }
            }
        }
    }
}
