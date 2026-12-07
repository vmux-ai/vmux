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
    HttpExplorerSendRequest, HttpExplorerUiState, SqlExplorerRunRequest, SqlExplorerUiState,
};

const HTTP_METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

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
    let mut method = use_signal(|| "GET".to_string());
    let mut url = use_signal(|| "http://localhost:8080/health".to_string());
    let mut headers_text = use_signal(|| "Accept: application/json".to_string());
    let mut body = use_signal(String::new);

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
                                let active = method() == verb;
                                let owned = verb.to_string();
                                rsx! {
                                    Button {
                                        key: "{verb}",
                                        variant: if active { ButtonVariant::Primary } else { ButtonVariant::Secondary },
                                        size: ButtonSize::Xs,
                                        onclick: move |_| method.set(owned.clone()),
                                        "{verb}"
                                    }
                                }
                            }
                        }
                    }
                    div { class: "min-w-60 flex-1",
                        Input {
                            value: url(),
                            size: InputSize::Sm,
                            placeholder: translate("explorer-http-url-placeholder"),
                            oninput: move |event: FormEvent| url.set(event.value()),
                        }
                    }
                    Button {
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        disabled: state.loading || url.read().trim().is_empty(),
                        onclick: move |_| {
                            let _ = send(&HttpExplorerSendRequest {
                                method: method.read().clone(),
                                url: url.read().clone(),
                                headers_text: headers_text.read().clone(),
                                body: body.read().clone(),
                            });
                        },
                        {translate("explorer-http-send")}
                    }
                }
                div { class: "grid grid-cols-1 gap-3 md:grid-cols-2",
                    Textarea {
                        value: headers_text(),
                        rows: 3,
                        placeholder: translate("explorer-http-headers-placeholder"),
                        oninput: move |event: FormEvent| headers_text.set(event.value()),
                    }
                    Textarea {
                        value: body(),
                        rows: 3,
                        placeholder: translate("explorer-http-body-placeholder"),
                        oninput: move |event: FormEvent| body.set(event.value()),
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
    let mut connection = use_signal(|| ":memory:".to_string());
    let mut query = use_signal(|| "SELECT 1 AS ok;".to_string());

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
                            value: connection(),
                            size: InputSize::Sm,
                            placeholder: translate("explorer-sql-connection-placeholder"),
                            oninput: move |event: FormEvent| connection.set(event.value()),
                        }
                    }
                    Button {
                        variant: ButtonVariant::Primary,
                        size: ButtonSize::Sm,
                        disabled: state.loading || query.read().trim().is_empty(),
                        onclick: move |_| {
                            let _ = send(&SqlExplorerRunRequest {
                                connection: connection.read().clone(),
                                query: query.read().clone(),
                            });
                        },
                        {translate("explorer-sql-run")}
                    }
                }
                Textarea {
                    value: query(),
                    rows: 4,
                    placeholder: translate("explorer-sql-query-placeholder"),
                    oninput: move |event: FormEvent| query.set(event.value()),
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
