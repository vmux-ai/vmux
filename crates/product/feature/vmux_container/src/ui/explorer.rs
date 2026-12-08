#![allow(non_snake_case)]

use dioxus::prelude::*;
use vmux_ui::components::badge::Badge;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::input::{Input, InputSize};
use vmux_ui::components::page::PageShell;
use vmux_ui::components::textarea::Textarea;
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::translate;

use crate::explorer::{
    HttpExplorerDraftRequest, HttpExplorerSendRequest, HttpExplorerUiState,
    SqlExplorerDraftRequest, SqlExplorerRunRequest, SqlExplorerUiState,
};

const HTTP_METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];
const DEFAULT_HTTP_METHOD: &str = "GET";
const DEFAULT_HTTP_URL: &str = "http://localhost:8080/health";
const DEFAULT_HTTP_HEADERS: &str = "Accept: application/json";
const DEFAULT_SQL_CONNECTION: &str = ":memory:";
const DEFAULT_SQL_QUERY: &str = "SELECT 1 AS ok;";

#[vmux_page::page(
    page = "http",
    component = HttpExplorerView,
    document_url = "vmux://http/",
    no_favicon,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::explorer::HttpExplorerUiState]
)]
pub(crate) struct HttpPage;

#[vmux_page::page(
    page = "sql",
    component = SqlExplorerView,
    document_url = "vmux://sql/",
    no_favicon,
    states = [vmux_api::address::PageAddressUiState, vmux_ui::theme::ThemeUiState, crate::explorer::SqlExplorerUiState]
)]
pub(crate) struct SqlPage;

#[component]
pub fn HttpExplorerView() -> Element {
    use_theme();
    let ui = use_ui_state::<HttpExplorerUiState>().state;
    let state = ui.read().clone();
    let method = if state.initialized {
        state.method.clone()
    } else {
        DEFAULT_HTTP_METHOD.to_string()
    };
    let url = if state.initialized {
        state.url.clone()
    } else {
        DEFAULT_HTTP_URL.to_string()
    };
    let headers_text = if state.initialized {
        state.headers_text.clone()
    } else {
        DEFAULT_HTTP_HEADERS.to_string()
    };
    let body = if state.initialized {
        state.request_body.clone()
    } else {
        String::new()
    };
    let send_method = method.clone();
    let send_url = url.clone();
    let send_headers = headers_text.clone();
    let send_body = body.clone();
    let url_method = method.clone();
    let url_headers = headers_text.clone();
    let url_body = body.clone();
    let headers_method = method.clone();
    let headers_url = url.clone();
    let headers_body = body.clone();
    let body_method = method.clone();
    let body_url = url.clone();
    let body_headers = headers_text.clone();

    rsx! {
        PageShell {
            div { class: "flex h-full min-h-0 flex-col gap-3 overflow-hidden bg-background p-4 text-foreground",
                div { class: "flex items-center justify-between gap-2",
                    h1 { class: "text-sm font-semibold tracking-tight",
                        {translate("explorer-http-title")}
                    }
                    if let Some(code) = state.status_code {
                        div { class: "flex items-center gap-1.5",
                            Badge { "HTTP {code}" }
                            Badge { "{state.elapsed_ms} ms" }
                        }
                    }
                }
                div { class: "flex flex-wrap items-center gap-2",
                    div { class: "flex items-center gap-1",
                        for verb in HTTP_METHODS {
                            {
                                let active = method == verb;
                                let owned = verb.to_string();
                                let btn_url = url.clone();
                                let btn_headers = headers_text.clone();
                                let btn_body = body.clone();
                                rsx! {
                                    Button {
                                        key: "{verb}",
                                        variant: if active { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                                        size: ButtonSize::Xs,
                                        onclick: move |_| {
                                            let _ = send(&HttpExplorerDraftRequest {
                                                method: owned.clone(),
                                                url: btn_url.clone(),
                                                headers_text: btn_headers.clone(),
                                                body: btn_body.clone(),
                                            });
                                        },
                                        "{verb}"
                                    }
                                }
                            }
                        }
                    }
                    div { class: "min-w-60 flex-1",
                        Input {
                            value: url.clone(),
                            size: InputSize::Sm,
                            placeholder: translate("explorer-http-url-placeholder"),
                            oninput: move |event: FormEvent| {
                                let _ = send(&HttpExplorerDraftRequest {
                                    method: url_method.clone(),
                                    url: event.value(),
                                    headers_text: url_headers.clone(),
                                    body: url_body.clone(),
                                });
                            },
                        }
                    }
                    Button {
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        disabled: state.loading || url.trim().is_empty(),
                        onclick: move |_| {
                            let _ = send(&HttpExplorerSendRequest {
                                method: send_method.clone(),
                                url: send_url.clone(),
                                headers_text: send_headers.clone(),
                                body: send_body.clone(),
                            });
                        },
                        {translate("explorer-http-send")}
                    }
                }
                div { class: "grid grid-cols-1 gap-3 md:grid-cols-2",
                    Textarea {
                        value: headers_text.clone(),
                        rows: 3,
                        placeholder: translate("explorer-http-headers-placeholder"),
                        oninput: move |event: FormEvent| {
                            let _ = send(&HttpExplorerDraftRequest {
                                method: headers_method.clone(),
                                url: headers_url.clone(),
                                headers_text: event.value(),
                                body: headers_body.clone(),
                            });
                        },
                    }
                    Textarea {
                        value: body.clone(),
                        rows: 3,
                        placeholder: translate("explorer-http-body-placeholder"),
                        oninput: move |event: FormEvent| {
                            let _ = send(&HttpExplorerDraftRequest {
                                method: body_method.clone(),
                                url: body_url.clone(),
                                headers_text: body_headers.clone(),
                                body: event.value(),
                            });
                        },
                    }
                }
                if !state.error.is_empty() {
                    div { class: "rounded-md border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive",
                        "{state.error}"
                    }
                }
                div { class: "flex min-h-0 flex-1 flex-col gap-2 overflow-hidden",
                    if !state.response_headers.is_empty() {
                        pre { class: "max-h-28 shrink-0 overflow-auto rounded-md border border-border bg-surface-elevated p-2 font-mono text-ui-xs text-muted-foreground",
                            "{state.response_headers}"
                        }
                    }
                    pre { class: "min-h-0 flex-1 overflow-auto rounded-md border border-border bg-card p-3 font-mono text-xs leading-relaxed text-foreground",
                        if state.response_body.is_empty() {
                            {translate("explorer-http-empty")}
                        } else {
                            "{state.response_body}"
                        }
                    }
                }
            }
        }
    }
}

#[component]
pub fn SqlExplorerView() -> Element {
    use_theme();
    let ui = use_ui_state::<SqlExplorerUiState>().state;
    let state = ui.read().clone();
    let connection = if state.initialized {
        state.connection.clone()
    } else {
        DEFAULT_SQL_CONNECTION.to_string()
    };
    let query = if state.initialized {
        state.query.clone()
    } else {
        DEFAULT_SQL_QUERY.to_string()
    };
    let conn_query = query.clone();
    let run_connection = connection.clone();
    let run_query = query.clone();
    let query_connection = connection.clone();

    rsx! {
        PageShell {
            div { class: "flex h-full min-h-0 flex-col gap-3 overflow-hidden bg-background p-4 text-foreground",
                div { class: "flex items-center justify-between gap-2",
                    h1 { class: "text-sm font-semibold tracking-tight",
                        {translate("explorer-sql-title")}
                    }
                    if !state.columns.is_empty() {
                        div { class: "flex items-center gap-1.5",
                            Badge { "{state.row_count} rows" }
                            Badge { "{state.elapsed_ms} ms" }
                        }
                    }
                }
                div { class: "flex flex-wrap items-center gap-2",
                    div { class: "min-w-60 flex-1",
                        Input {
                            value: connection.clone(),
                            size: InputSize::Sm,
                            placeholder: translate("explorer-sql-connection-placeholder"),
                            oninput: move |event: FormEvent| {
                                let _ = send(&SqlExplorerDraftRequest {
                                    connection: event.value(),
                                    query: conn_query.clone(),
                                });
                            },
                        }
                    }
                    Button {
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        disabled: state.loading || query.trim().is_empty(),
                        onclick: move |_| {
                            let _ = send(&SqlExplorerRunRequest {
                                connection: run_connection.clone(),
                                query: run_query.clone(),
                            });
                        },
                        {translate("explorer-sql-run")}
                    }
                }
                Textarea {
                    value: query.clone(),
                    rows: 4,
                    placeholder: translate("explorer-sql-query-placeholder"),
                    oninput: move |event: FormEvent| {
                        let _ = send(&SqlExplorerDraftRequest {
                            connection: query_connection.clone(),
                            query: event.value(),
                        });
                    },
                }
                if !state.error.is_empty() {
                    div { class: "rounded-md border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive",
                        "{state.error}"
                    }
                }
                div { class: "min-h-0 flex-1 overflow-auto rounded-md border border-border bg-card",
                    if state.columns.is_empty() {
                        div { class: "p-6 text-center text-xs text-muted-foreground",
                            {translate("explorer-sql-empty")}
                        }
                    } else {
                        table { class: "w-full border-collapse text-left font-mono text-xs",
                            thead { class: "sticky top-0 border-b border-border bg-surface-elevated text-muted-foreground",
                                tr {
                                    for column in state.columns.iter() {
                                        th { class: "px-3 py-2 font-medium", "{column}" }
                                    }
                                }
                            }
                            tbody { class: "divide-y divide-border/50",
                                for (row_idx, row) in state.rows.iter().enumerate() {
                                    tr { key: "{row_idx}", class: "hover:bg-foreground/[0.03]",
                                        for (col_idx, cell) in row.iter().enumerate() {
                                            td { key: "{col_idx}", class: "px-3 py-1.5 text-foreground", "{cell}" }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
