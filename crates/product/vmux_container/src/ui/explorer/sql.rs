use dioxus::prelude::*;
use vmux_api::icon::BuiltinIcon;
use vmux_ui::components::button::{Button, ButtonSize, ButtonVariant};
use vmux_ui::components::copy::CopyButton;
use vmux_ui::components::master_detail_shell::MasterDetailShell;
use vmux_ui::components::page::PageShell;
use vmux_ui::hooks::{send, use_theme, use_ui_state};
use vmux_ui::i18n::translate;
use vmux_ui::icon::{BuiltinIconView, LineIcon, LineIconView};

use super::sql_highlight::SqlHighlightView;
use crate::explorer::{
    SqlExplorerDraftRequest, SqlExplorerRunRequest, SqlExplorerUiState, SqlHistoryRow,
    SqlTableSchema,
};

const DEFAULT_SQL_CONNECTION: &str = ":memory:";
const DEFAULT_SQL_QUERY: &str = "SELECT 1 AS ok;";

const SQL_SNIPPETS: [(&str, &str); 3] = [
    (
        "Service Latency",
        "WITH services(service, region, p95_ms, error_rate, status) AS (\n  VALUES\n    ('pulse-api', 'eu-west-1', 18, '0.02%', 'healthy'),\n    ('auth-gateway', 'eu-west-1', 24, '0.01%', 'healthy'),\n    ('billing-worker', 'us-east-1', 61, '0.14%', 'degraded'),\n    ('search-index', 'eu-west-1', 14, '0.00%', 'healthy')\n)\nSELECT service, region, p95_ms, error_rate, status\nFROM services\nORDER BY p95_ms DESC;",
    ),
    (
        "SQLite Tables",
        "SELECT name, type\nFROM sqlite_master\nWHERE type IN ('table', 'view')\nORDER BY name;",
    ),
    (
        "Health Check",
        "SELECT 1 AS ok, sqlite_version() AS engine;",
    ),
];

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
    let key_connection = connection.clone();
    let key_query = query.clone();
    let query_connection = connection.clone();
    let clear_connection = connection.clone();
    let elapsed_label = if state.elapsed_ms == 0 {
        "< 1 ms".to_string()
    } else {
        format!("{} ms", state.elapsed_ms)
    };
    let numeric_columns: Vec<bool> = (0..state.columns.len())
        .map(|col_idx| {
            !state.rows.is_empty()
                && state.rows.iter().all(|row| {
                    row.get(col_idx).is_some_and(|cell| {
                        let trimmed = cell.trim().trim_end_matches('%');
                        !trimmed.is_empty() && trimmed.parse::<f64>().is_ok()
                    })
                })
        })
        .collect();
    let copy_tsv = if state.columns.is_empty() {
        String::new()
    } else {
        let mut lines = Vec::with_capacity(state.rows.len() + 1);
        lines.push(state.columns.join("\t"));
        for row in &state.rows {
            lines.push(row.join("\t"));
        }
        lines.join("\n")
    };
    let status_columns: Vec<bool> = state
        .columns
        .iter()
        .map(|col| col.eq_ignore_ascii_case("status"))
        .collect();

    rsx! {
        PageShell {
            MasterDetailShell {
                sidebar_width: 224,
                sidebar_label: translate("explorer-sql-tables"),
                detail_label: translate("explorer-sql-results"),
                mobile_detail_active: true,
                sidebar: rsx! {
                    SqlSidebar {
                        connection: connection.clone(),
                        tables: state.tables.clone(),
                        history: state.history.clone(),
                    }
                },
                detail: rsx! {
                    div { class: "flex min-h-0 min-w-0 flex-1 flex-col gap-3 overflow-hidden p-4",
                    div { class: "flex flex-wrap items-center gap-2 rounded-xl border border-border/70 bg-card p-1.5",
                        div { class: "flex h-8 w-8 shrink-0 items-center justify-center rounded-lg bg-foreground/[0.04] text-muted-foreground",
                            BuiltinIconView { icon: BuiltinIcon::Server, class: "size-3.5".to_string() }
                        }
                        input {
                            r#type: "text",
                            value: "{connection}",
                            placeholder: translate("explorer-sql-connection-placeholder"),
                            class: "h-8 min-w-48 flex-1 bg-transparent px-1 font-mono text-xs text-foreground outline-none placeholder:text-muted-foreground/60",
                            oninput: move |event: FormEvent| {
                                let _ = send(&SqlExplorerDraftRequest {
                                    connection: event.value(),
                                    query: conn_query.clone(),
                                });
                            },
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
                            span { class: "ml-1.5 font-mono text-[10px] opacity-65", "⌘↵" }
                        }
                    }
                    div { class: "flex shrink-0 flex-col overflow-hidden rounded-xl border border-border/70 bg-card",
                        div { class: "flex items-center justify-between gap-2 border-b border-border/60 bg-foreground/[0.02] px-3 py-1.5",
                            span { class: "font-mono text-[10px] font-semibold uppercase tracking-[0.08em] text-muted-foreground",
                                "SQL"
                            }
                            button {
                                r#type: "button",
                                class: "cursor-pointer rounded-md px-2 py-0.5 text-[11px] text-muted-foreground transition-colors hover:bg-foreground/[0.06] hover:text-foreground",
                                onclick: move |_| {
                                    let _ = send(&SqlExplorerDraftRequest {
                                        connection: clear_connection.clone(),
                                        query: String::new(),
                                    });
                                },
                                "{translate(\"explorer-sql-clear\")}"
                            }
                        }
                        div { class: "relative w-full",
                            SqlHighlightView { query: query.clone() }
                            textarea {
                                value: "{query}",
                                rows: 5,
                                spellcheck: "false",
                                placeholder: translate("explorer-sql-query-placeholder"),
                                class: "relative z-10 block w-full resize-none bg-transparent p-3 font-mono text-xs leading-relaxed text-transparent caret-foreground outline-none selection:bg-primary/20 placeholder:text-muted-foreground/60",
                                oninput: move |event: FormEvent| {
                                    let _ = send(&SqlExplorerDraftRequest {
                                        connection: query_connection.clone(),
                                        query: event.value(),
                                    });
                                },
                                onkeydown: move |event: KeyboardEvent| {
                                    if event.key() == Key::Enter
                                        && (event.modifiers().meta() || event.modifiers().ctrl())
                                        && !key_query.trim().is_empty()
                                    {
                                        event.prevent_default();
                                        let _ = send(&SqlExplorerRunRequest {
                                            connection: key_connection.clone(),
                                            query: key_query.clone(),
                                        });
                                    }
                                },
                            }
                        }
                    }
                    if !state.error.is_empty() {
                        div { class: "rounded-lg border border-destructive/30 bg-destructive/10 px-3 py-2 text-xs text-destructive",
                            "{state.error}"
                        }
                    }
                    div { class: "flex min-h-0 flex-1 flex-col overflow-hidden rounded-xl border border-border/70 bg-card",
                        div { class: "flex items-center justify-between gap-2 border-b border-border/60 bg-foreground/[0.02] px-3 py-1.5",
                            span { class: "text-[11px] font-semibold text-foreground/90",
                                "{translate(\"explorer-sql-results\")}"
                            }
                            if !state.columns.is_empty() {
                                div { class: "flex items-center gap-1.5",
                                    span { class: "rounded-md bg-success/15 px-1.5 py-0.5 font-mono text-[10px] font-semibold text-success",
                                        "{state.row_count} rows"
                                    }
                                    span { class: "rounded-md bg-foreground/[0.06] px-1.5 py-0.5 font-mono text-[10px] text-muted-foreground",
                                        "{elapsed_label}"
                                    }
                                    CopyButton {
                                        text: copy_tsv.clone(),
                                        label: translate("common-copy"),
                                        class: "inline-flex h-6 cursor-pointer items-center rounded-md px-2 text-[11px] text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground".to_string(),
                                    }
                                }
                            }
                        }
                        if state.columns.is_empty() {
                            div { class: "flex min-h-0 flex-1 flex-col items-center justify-center gap-2 p-6 text-center",
                                LineIconView { icon: LineIcon::List, class: "size-6 text-muted-foreground/45".to_string() }
                                p { class: "max-w-xs text-xs text-muted-foreground",
                                    "{translate(\"explorer-sql-empty\")}"
                                }
                            }
                        } else {
                            div { class: "min-h-0 flex-1 overflow-auto",
                                table { class: "w-full border-collapse text-left font-mono text-xs",
                                    thead { class: "sticky top-0 border-b border-border/70 bg-card text-muted-foreground",
                                        tr {
                                            th { class: "w-10 px-3 py-2 text-right text-[10px] font-medium text-muted-foreground/60", "#" }
                                            for (col_idx, column) in state.columns.iter().enumerate() {
                                                th {
                                                    class: if numeric_columns.get(col_idx).copied().unwrap_or(false) {
                                                        "px-4 py-2 text-right text-[11px] font-semibold text-foreground/85"
                                                    } else {
                                                        "px-4 py-2 text-[11px] font-semibold text-foreground/85"
                                                    },
                                                    "{column}"
                                                }
                                            }
                                        }
                                    }
                                    tbody { class: "divide-y divide-border/45",
                                        for (row_idx, row) in state.rows.iter().enumerate() {
                                            tr { key: "{row_idx}", class: "transition-colors hover:bg-foreground/[0.03]",
                                                td { class: "px-3 py-1.5 text-right text-[10px] tabular-nums text-muted-foreground/55",
                                                    "{row_idx + 1}"
                                                }
                                                for (col_idx, cell) in row.iter().enumerate() {
                                                    td {
                                                        key: "{col_idx}",
                                                        class: if numeric_columns.get(col_idx).copied().unwrap_or(false) {
                                                            "px-4 py-1.5 text-right tabular-nums text-foreground"
                                                        } else if status_columns.get(col_idx).copied().unwrap_or(false) {
                                                            match cell.trim().to_ascii_lowercase().as_str() {
                                                                "degraded" | "warning" | "slow" => "px-4 py-1.5 font-medium text-warning",
                                                                "error" | "failed" | "down" | "unhealthy" => "px-4 py-1.5 font-medium text-destructive",
                                                                "healthy" | "ok" | "active" => "px-4 py-1.5 text-success",
                                                                _ => "px-4 py-1.5 text-foreground",
                                                            }
                                                        } else {
                                                            "px-4 py-1.5 text-foreground"
                                                        },
                                                        "{cell}"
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
                },
            }
        }
    }
}

#[component]
fn SqlSidebar(
    connection: String,
    tables: Vec<SqlTableSchema>,
    history: Vec<SqlHistoryRow>,
) -> Element {
    rsx! {
        div { class: "flex flex-col gap-4 p-3",
            if !tables.is_empty() {
                div { class: "flex flex-col gap-1.5",
                    p { class: "px-1.5 text-[10px] font-semibold uppercase tracking-[0.08em] text-muted-foreground",
                        "{translate(\"explorer-sql-tables\")}"
                    }
                    for table in tables {
                        {
                            let conn = connection.clone();
                            let escaped = table.name.replace('"', "\"\"");
                            let q = format!("SELECT *\nFROM \"{escaped}\"\nLIMIT 50;");
                            let cols_summary = table.columns.join(", ");
                            let col_count = table.columns.len();
                            rsx! {
                                button {
                                    key: "sql-table-{table.name}",
                                    r#type: "button",
                                    class: "flex w-full cursor-pointer flex-col gap-0.5 rounded-lg px-2 py-1.5 text-left transition-colors hover:bg-foreground/[0.05]",
                                    onclick: move |_| {
                                        let _ = send(&SqlExplorerRunRequest {
                                            connection: conn.clone(),
                                            query: q.clone(),
                                        });
                                    },
                                    div { class: "flex w-full items-center justify-between gap-1.5",
                                        div { class: "flex min-w-0 items-center gap-1.5",
                                            LineIconView { icon: LineIcon::List, class: "size-3 shrink-0 text-muted-foreground".to_string() }
                                            span { class: "truncate font-mono text-[11px] font-medium text-foreground/90", "{table.name}" }
                                        }
                                        span { class: "shrink-0 rounded bg-foreground/[0.06] px-1 py-px font-mono text-[9px] text-muted-foreground",
                                            "{col_count}c"
                                        }
                                    }
                                    if !cols_summary.is_empty() {
                                        span { class: "truncate pl-4.5 font-mono text-[10px] text-muted-foreground/75",
                                            "{cols_summary}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            div { class: "flex flex-col gap-1",
                p { class: "px-1.5 text-[10px] font-semibold uppercase tracking-[0.08em] text-muted-foreground",
                    "{translate(\"explorer-sql-snippets\")}"
                }
                for (label, sql) in SQL_SNIPPETS {
                    {
                        let conn = connection.clone();
                        let q = sql.to_string();
                        rsx! {
                            button {
                                key: "{label}",
                                r#type: "button",
                                class: "flex w-full cursor-pointer items-center gap-2 rounded-lg px-2 py-1.5 text-left text-xs text-foreground/85 transition-colors hover:bg-foreground/[0.05]",
                                onclick: move |_| {
                                    let _ = send(&SqlExplorerRunRequest {
                                        connection: conn.clone(),
                                        query: q.clone(),
                                    });
                                },
                                LineIconView { icon: LineIcon::Play, class: "size-3 shrink-0 text-muted-foreground".to_string() }
                                span { class: "min-w-0 flex-1 truncate", "{label}" }
                            }
                        }
                    }
                }
            }
            if !history.is_empty() {
                div { class: "flex flex-col gap-1",
                    p { class: "px-1.5 text-[10px] font-semibold uppercase tracking-[0.08em] text-muted-foreground",
                        "{translate(\"explorer-sql-history\")}"
                    }
                    for (idx, row) in history.into_iter().enumerate() {
                        {
                            let conn = row.connection.clone();
                            let q = row.query.clone();
                            let preview = row.query.lines().next().unwrap_or("").trim().to_string();
                            rsx! {
                                button {
                                    key: "sql-hist-{idx}",
                                    r#type: "button",
                                    class: "flex w-full cursor-pointer items-center justify-between gap-2 rounded-lg px-2 py-1.5 text-left transition-colors hover:bg-foreground/[0.05]",
                                    onclick: move |_| {
                                        let _ = send(&SqlExplorerDraftRequest {
                                            connection: conn.clone(),
                                            query: q.clone(),
                                        });
                                    },
                                    span { class: "min-w-0 flex-1 truncate font-mono text-[10px] text-muted-foreground",
                                        "{preview}"
                                    }
                                    span { class: "shrink-0 rounded bg-foreground/[0.06] px-1 py-px font-mono text-[9px] text-muted-foreground",
                                        "{row.row_count}r"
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
