use dioxus::prelude::*;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;

use crate::event::{
    SimulatorLogsClearRequest, SimulatorLogsFilterRequest, SimulatorLogsRefreshRequest,
    SimulatorToggleLogsRequest,
};

#[component]
pub(super) fn SimulatorLogsPane(filter: String, lines: Vec<String>) -> Element {
    let filter_lower = filter.trim().to_ascii_lowercase();
    let visible: Vec<String> = lines
        .into_iter()
        .filter(|line| filter_lower.is_empty() || line.to_ascii_lowercase().contains(&filter_lower))
        .collect();
    rsx! {
        aside { class: "flex h-full w-80 shrink-0 flex-col border-l border-border bg-surface-elevated text-foreground sm:w-96",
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
                    value: filter,
                    size: InputSize::Sm,
                    placeholder: translate("simulator-logs-filter-placeholder"),
                    oninput: move |event: FormEvent| {
                        let _ = send(&SimulatorLogsFilterRequest {
                            query: event.value(),
                        });
                    },
                }
            }
            div { class: "min-h-0 flex-1 overflow-y-auto px-3 py-2 font-mono text-ui-xs leading-relaxed text-muted-foreground",
                if visible.is_empty() {
                    div { class: "py-6 text-center text-muted-foreground",
                        {translate("simulator-logs-empty")}
                    }
                } else {
                    for (idx, line) in visible.iter().enumerate() {
                        div {
                            key: "{idx}",
                            class: "break-all border-b border-border/40 py-0.5 text-foreground/90",
                            "{line}"
                        }
                    }
                }
            }
        }
    }
}
