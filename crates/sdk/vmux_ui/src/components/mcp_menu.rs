use dioxus::prelude::*;
use vmux_api::mcp::{McpServerEntry, McpServerStatus, McpServersUiState};

use crate::components::connector_icon::ConnectorIcon;
use crate::components::prompt_box::{PromptMenuRow, PromptPopup, PromptPopupPlacement};
use crate::i18n::translate;
use crate::navigation::PageNavigation;

#[component]
pub fn McpMenu(
    state: McpServersUiState,
    entries: Vec<McpServerEntry>,
    selected: usize,
    #[props(default)] placement: PromptPopupPlacement,
    #[props(default)] disabled_servers: Vec<String>,
    #[props(default)] connectors_url: Option<String>,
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
                div { class: "mx-3 mb-2 whitespace-pre-wrap rounded-lg bg-destructive-subtle px-3 py-2 text-xs text-destructive ring-1 ring-inset ring-destructive-border",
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
                        let status = if server_pending {
                            translate("mobile-pair-connecting")
                        } else {
                            translate(match server.status {
                                McpServerStatus::Available => "vault-connect",
                                McpServerStatus::Configured => "tools-managed",
                                McpServerStatus::Connected => "services-connected",
                                McpServerStatus::AuthenticationRequired => "vault-connect",
                                McpServerStatus::Failed => "common-retry",
                            })
                        };
                        let description = server.account.clone().unwrap_or_else(|| {
                            if server.id == "linear" {
                                translate("mcp-linear-description")
                            } else {
                                server.description.clone()
                            }
                        });
                        let status_class = if server_pending {
                            "shrink-0 text-xs text-muted-foreground"
                        } else {
                            match server.status {
                                McpServerStatus::Connected => {
                                    "flex shrink-0 items-center gap-1.5 text-xs text-success"
                                }
                                McpServerStatus::AuthenticationRequired
                                | McpServerStatus::Failed => "shrink-0 text-xs text-warning",
                                McpServerStatus::Available | McpServerStatus::Configured => {
                                    "shrink-0 text-xs text-muted-foreground"
                                }
                            }
                        };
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
                                class: String::from(PromptMenuRow {
                                    at_cursor: index == selected,
                                }),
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
                                            "shrink-0 rounded-full bg-success-subtle px-2 py-0.5 text-ui-xs font-medium text-success hover:bg-success/25"
                                        } else {
                                            "shrink-0 rounded-full bg-surface-hover px-2 py-0.5 text-ui-xs font-medium text-muted-foreground hover:bg-surface-selected"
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
                                span { class: status_class,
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
            if let Some(connectors_url) = connectors_url.filter(|url| !url.trim().is_empty()) {
                button {
                    r#type: "button",
                    class: "block px-3.5 py-2 text-xs text-muted-foreground",
                    onclick: move |event| {
                        let () = PageNavigation::from((connectors_url.clone(), &event)).into();
                        on_dismiss.call(());
                    },
                    {translate("connectors-manage")}
                }
            }
        }
    }
}
