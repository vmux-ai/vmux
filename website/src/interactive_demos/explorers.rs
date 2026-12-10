use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::prelude::*;
use dioxus::prelude::*;

use super::ecs_bridge::use_ecs_host;
use crate::i18n::t;

const HTTP_ENDPOINTS: &[(&str, &str, &str, &str)] = &[
    (
        "GET",
        "http://127.0.0.1:8080/api/health",
        "200 OK · 12 ms",
        "{\n  \"status\": \"healthy\",\n  \"vm\": \"apple-silicon-linux\",\n  \"postgres\": \"ready\",\n  \"uptime_sec\": 1842\n}",
    ),
    (
        "POST",
        "http://127.0.0.1:8080/api/sessions",
        "201 Created · 28 ms",
        "{\n  \"sid\": \"sess_01j9x4k\",\n  \"agent\": \"codex\",\n  \"worktree\": \"vmx-742\",\n  \"state\": \"running\"\n}",
    ),
];

struct SqlPreset {
    query: &'static str,
    meta: &'static str,
    rows: &'static [(&'static str, &'static str, &'static str)],
}

const SQL_PRESETS: &[SqlPreset] = &[
    SqlPreset {
        query: "SELECT service, status, latency_ms FROM health_checks ORDER BY latency_ms DESC LIMIT 3;",
        meta: "3 rows · 1.4 ms (SQLite)",
        rows: &[
            ("api-gateway", "200 OK", "18 ms"),
            ("postgres-primary", "healthy", "4 ms"),
            ("redis-cache", "healthy", "1 ms"),
        ],
    },
    SqlPreset {
        query: "SELECT agent, count(*) AS turns, avg(ms) FROM session_metrics GROUP BY agent;",
        meta: "3 rows · 2.1 ms (Postgres)",
        rows: &[
            ("Claude Code", "14 turns", "620 ms"),
            ("Codex", "11 turns", "540 ms"),
            ("Mistral Vibe", "9 turns", "490 ms"),
        ],
    },
];

#[derive(Resource, Clone, Copy, PartialEq, Eq)]
struct ExplorerUiState {
    preset_idx: usize,
    run_count: usize,
}

#[derive(Message, Clone, Copy)]
enum ExplorerUiEvent {
    SelectPreset(usize),
    Execute,
}

fn handle_explorer(mut events: MessageReader<ExplorerUiEvent>, mut state: ResMut<ExplorerUiState>) {
    for event in events.read() {
        match *event {
            ExplorerUiEvent::SelectPreset(idx) => state.preset_idx = idx,
            ExplorerUiEvent::Execute => state.run_count += 1,
        }
    }
}

fn setup_explorer(world: &mut World, schedule: &mut Schedule) {
    world.insert_resource(ExplorerUiState {
        preset_idx: 0,
        run_count: 1,
    });
    schedule.add_systems(handle_explorer);
}

fn project_explorer(world: &mut World) -> ExplorerUiState {
    *world.resource::<ExplorerUiState>()
}

#[component]
pub fn HttpExplorerDemo() -> Element {
    let host = use_ecs_host::<ExplorerUiState, ExplorerUiEvent>(setup_explorer, project_explorer);
    let state = host.state();
    let (method, url, status, body) = HTTP_ENDPOINTS[state.preset_idx % HTTP_ENDPOINTS.len()];

    rsx! {
        div { class: "flex flex-1 flex-col gap-3",
            div { class: "flex flex-wrap items-center gap-2 rounded-lg border border-border bg-surface/60 p-2",
                for (idx, (m, _, _, _)) in HTTP_ENDPOINTS.iter().enumerate() {
                    button {
                        r#type: "button",
                        class: if state.preset_idx == idx {
                            "cursor-pointer rounded-md bg-text px-2.5 py-1 font-mono text-[11px] font-semibold text-bg"
                        } else {
                            "cursor-pointer rounded-md border border-border bg-bg px-2.5 py-1 font-mono text-[11px] text-text-muted hover:text-text"
                        },
                        onclick: {
                            let host = host.clone();
                            move |_| host.send(ExplorerUiEvent::SelectPreset(idx))
                        },
                        "{m}"
                    }
                }
                span { class: "min-w-0 flex-1 truncate rounded-md border border-border bg-bg px-2.5 py-1 font-mono text-xs text-text",
                    "{url}"
                }
                button {
                    r#type: "button",
                    class: "cursor-pointer rounded-md bg-text px-3 py-1 text-xs font-medium text-bg hover:opacity-90",
                    onclick: {
                        let host = host.clone();
                        move |_| host.send(ExplorerUiEvent::Execute)
                    },
                    "▶ {t(\"demo-toolbar-run\")}"
                }
            }

            div { class: "flex flex-1 flex-col overflow-hidden rounded-xl border border-border bg-code-bg",
                div { class: "flex items-center justify-between border-b border-border bg-surface/60 px-3 py-2 font-mono text-[11px]",
                    span { class: "text-emerald-600 dark:text-emerald-400", "{method} · {status}" }
                    span { class: "text-text-faint", "vmux://http/ · #{state.run_count}" }
                }
                pre { class: "m-0 flex-1 overflow-x-auto p-3.5 font-mono text-xs leading-relaxed text-text",
                    "{body}"
                }
            }
        }
    }
}

#[component]
pub fn SqlExplorerDemo() -> Element {
    let host = use_ecs_host::<ExplorerUiState, ExplorerUiEvent>(setup_explorer, project_explorer);
    let state = host.state();
    let preset = &SQL_PRESETS[state.preset_idx % SQL_PRESETS.len()];
    let (query, meta, rows) = (preset.query, preset.meta, preset.rows);

    rsx! {
        div { class: "flex flex-1 flex-col gap-3",
            div { class: "flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-surface/60 px-3 py-2",
                div { class: "flex items-center gap-1.5",
                    for (idx, label) in ["SQLite · health_checks", "Postgres · session_metrics"].iter().enumerate() {
                        button {
                            r#type: "button",
                            class: if state.preset_idx == idx {
                                "cursor-pointer rounded-md bg-text px-2.5 py-1 font-mono text-[11px] font-medium text-bg"
                            } else {
                                "cursor-pointer rounded-md border border-border bg-bg px-2.5 py-1 font-mono text-[11px] text-text-muted hover:text-text"
                            },
                            onclick: {
                                let host = host.clone();
                                move |_| host.send(ExplorerUiEvent::SelectPreset(idx))
                            },
                            "{label}"
                        }
                    }
                }
                button {
                    r#type: "button",
                    class: "cursor-pointer rounded-md bg-text px-3 py-1 text-xs font-medium text-bg hover:opacity-90",
                    onclick: {
                        let host = host.clone();
                        move |_| host.send(ExplorerUiEvent::Execute)
                    },
                    "▶ {t(\"demo-toolbar-run\")}"
                }
            }

            div { class: "rounded-lg border border-border bg-code-bg px-3.5 py-2.5 font-mono text-xs text-text",
                "{query}"
            }

            div { class: "flex flex-1 flex-col overflow-hidden rounded-xl border border-border bg-bg",
                div { class: "flex items-center justify-between border-b border-border bg-surface/60 px-3 py-1.5 font-mono text-[10px] text-text-muted",
                    span { "{meta}" }
                    span { "vmux://sql/ · run #{state.run_count}" }
                }
                div { class: "divide-y divide-border font-mono text-xs",
                    for (c1, c2, c3) in rows {
                        div { class: "grid grid-cols-3 gap-2 px-3 py-2",
                            span { class: "truncate font-medium text-text", "{c1}" }
                            span { class: "truncate text-text-muted", "{c2}" }
                            span { class: "truncate text-right text-text-faint", "{c3}" }
                        }
                    }
                }
            }
        }
    }
}
