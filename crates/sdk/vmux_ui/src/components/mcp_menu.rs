use dioxus::prelude::*;
use vmux_api::mcp::{McpServerEntry, McpServerStatus, McpServersUiState};

use crate::components::connector_icon::ConnectorIcon;
use crate::components::prompt_box::{PromptMenuRow, PromptPopup, PromptPopupPlacement};
use crate::i18n::translate;

#[component]
pub fn McpMenu(
    state: McpServersUiState,
    entries: Vec<McpServerEntry>,
    selected: usize,
    #[props(default)] placement: PromptPopupPlacement,
    #[props(default)] disabled_servers: Vec<String>,
    #[props(default)] on_toggle_session: Option<EventHandler<String>>,
    on_select: EventHandler<usize>,
    on_hover: EventHandler<usize>,
    on_dismiss: EventHandler<()>,
) -> Element {
    let pending = state
        .pending
        .as_ref()
        .map(|pending| pending.id.clone())
        .unwrap_or_default();
    let error = state
        .result
        .as_ref()
        .filter(|result| !result.success)
        .map(|result| result.message.clone())
        .unwrap_or_default();
    rsx! {
        PromptPopup {
            placement,
            heading: Some(translate("connectors-title")),
            on_dismiss: move |()| on_dismiss.call(()),
            if !error.is_empty() {
                div { class: "mx-3 mb-2 whitespace-pre-wrap rounded-lg bg-ansi-1/10 px-3 py-2 text-xs text-ansi-1 ring-1 ring-inset ring-ansi-1/20",
                    "{error}"
                }
            }
            if state.loading && !state.loaded {
                div { class: "mx-3 my-2 h-8 animate-pulse rounded bg-muted" }
            } else if entries.is_empty() {
                div { class: "px-3.5 py-2 text-sm text-muted-foreground", {translate("connectors-empty")} }
            } else {
                for (index, server) in entries.into_iter().enumerate() {
                    {
                        let server_pending = pending == server.id;
                        let status = McpServerText::status(server.status, server_pending);
                        let description = server
                            .account
                            .clone()
                            .unwrap_or_else(|| McpServerText::description(&server));
                        let attached = state.selected.contains(&server.id);
                        let scopeable = matches!(
                            server.status,
                            McpServerStatus::Connected | McpServerStatus::Configured
                        );
                        let session_enabled = !disabled_servers.iter().any(|id| id == &server.id);
                        let toggle_id = server.id.clone();
                        let row_disabled = (server.status == McpServerStatus::Configured
                            && !attached
                            && on_toggle_session.is_none())
                            || (!pending.is_empty() && !server_pending);
                        rsx! {
                            button {
                                key: "mcp-{server.id}",
                                r#type: "button",
                                class: PromptMenuRow::class(index == selected),
                                disabled: row_disabled,
                                onclick: move |_| on_select.call(index),
                                onmouseenter: move |_| on_hover.call(index),
                                ConnectorIcon { id: server.id.clone() }
                                span { class: "flex min-w-0 flex-1 flex-col",
                                    span { class: "truncate text-sm text-foreground", "{server.name}" }
                                    span { class: "truncate text-xs text-muted-foreground", "{description}" }
                                }
                                if scopeable && let Some(toggle) = on_toggle_session {
                                    span {
                                        class: if session_enabled {
                                            "shrink-0 rounded-full bg-success/15 px-2 py-0.5 text-[11px] font-medium text-success hover:bg-success/25"
                                        } else {
                                            "shrink-0 rounded-full bg-foreground/8 px-2 py-0.5 text-[11px] font-medium text-muted-foreground hover:bg-foreground/15"
                                        },
                                        title: translate("mcp-session-toggle-tooltip"),
                                        onclick: move |event| {
                                            event.stop_propagation();
                                            toggle.call(toggle_id.clone());
                                        },
                                        if session_enabled {
                                            {translate("mcp-session-on")}
                                        } else {
                                            {translate("mcp-session-off")}
                                        }
                                    }
                                }
                                span { class: McpServerText::status_class(server.status, server_pending),
                                    if (attached || server.status == McpServerStatus::Connected) && !server_pending {
                                        span { class: "size-1.5 rounded-full bg-success" }
                                        span { {translate(if attached { "connectors-selected" } else { "connectors-use" })} }
                                    } else {
                                        "{status}"
                                    }
                                }
                            }
                        }
                    }
                }
            }
            button {
                r#type: "button",
                class: "block px-3.5 py-2 text-xs text-muted-foreground",
                onclick: move |event| {
                    crate::navigation::PageNavigation::click("vmux://tools/connectors", &event);
                    on_dismiss.call(());
                },
                {translate("connectors-manage")}
            }
        }
    }
}

struct McpServerText;

impl McpServerText {
    fn description(server: &McpServerEntry) -> String {
        if server.id == "linear" {
            translate("mcp-linear-description")
        } else {
            server.description.clone()
        }
    }

    fn status(status: McpServerStatus, pending: bool) -> String {
        if pending {
            return translate("mobile-pair-connecting");
        }
        translate(match status {
            McpServerStatus::Available => "vault-connect",
            McpServerStatus::Configured => "tools-managed",
            McpServerStatus::Connected => "services-connected",
            McpServerStatus::AuthenticationRequired => "vault-connect",
            McpServerStatus::Failed => "common-retry",
        })
    }

    fn status_class(status: McpServerStatus, pending: bool) -> &'static str {
        if pending {
            return "shrink-0 text-xs text-muted-foreground";
        }
        match status {
            McpServerStatus::Connected => "flex shrink-0 items-center gap-1.5 text-xs text-success",
            McpServerStatus::AuthenticationRequired | McpServerStatus::Failed => {
                "shrink-0 text-xs text-amber-600 dark:text-amber-300"
            }
            McpServerStatus::Available | McpServerStatus::Configured => {
                "shrink-0 text-xs text-muted-foreground"
            }
        }
    }
}
