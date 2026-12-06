#![allow(non_snake_case)]

use dioxus::prelude::component;
use dioxus::prelude::*;
use vmux_ui::i18n::translate;

#[component]
pub(super) fn LogStream(logs: Vec<String>) -> Element {
    rsx! {
        div { class: "rounded-xl bg-foreground/[0.03] p-3",
            div { class: "mb-2 flex items-center justify-between",
                span { class: "text-[11px] font-medium uppercase tracking-wider text-muted-foreground",
                    {translate("workflows-logs")}
                }
                span { class: "font-mono text-[10px] text-muted-foreground", "{logs.len()}" }
            }
            div { class: "max-h-72 overflow-y-auto font-mono text-xs leading-relaxed",
                if logs.is_empty() {
                    div { class: "text-muted-foreground", {translate("workflows-logs-empty")} }
                } else {
                    for (idx, line) in logs.iter().enumerate() {
                        div {
                            key: "log-{idx}",
                            class: "whitespace-pre-wrap break-all text-foreground/90",
                            "{line}"
                        }
                    }
                }
            }
        }
    }
}
