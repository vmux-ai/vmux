use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::prelude::*;
use dioxus::prelude::*;

use super::ecs_bridge::use_ecs_host;
use crate::i18n::t;

const AGENTS: &[(&str, &str, bool, &str)] = &[
    (
        "Claude Code",
        "Cloud ACP",
        false,
        "Isolate each capture into /tmp/vmux-demo-shot-<slug> and trim Stack 1 after navigation.",
    ),
    (
        "Codex",
        "Cloud ACP",
        false,
        "Run browser_snapshot -> browser_fill -> browser_click so Start search executes organically.",
    ),
    (
        "Mistral Vibe",
        "Cloud ACP",
        false,
        "Add declarative StepMedia::Component so fine-grained chrome stays interactive on vmux.ai.",
    ),
    (
        "Ollama · qwen2.5-coder",
        "Local · 127.0.0.1:11434",
        true,
        "100% local inference inside Offline Space — zero outbound network requests.",
    ),
];

#[derive(Resource, Clone, Copy, PartialEq, Eq)]
struct CompareUiState(usize);

#[derive(Message, Clone, Copy)]
struct SelectComparePair(usize);

fn handle_compare(mut events: MessageReader<SelectComparePair>, mut state: ResMut<CompareUiState>) {
    for event in events.read() {
        state.0 = event.0;
    }
}

fn setup_compare(world: &mut World, schedule: &mut Schedule) {
    world.insert_resource(CompareUiState(0));
    schedule.add_systems(handle_compare);
}

fn project_compare(world: &mut World) -> CompareUiState {
    *world.resource::<CompareUiState>()
}

#[derive(Resource, Clone, Copy, PartialEq, Eq)]
struct OfflineUiState(bool);

#[derive(Message, Clone, Copy)]
struct ToggleOfflineMode;

fn handle_offline(mut events: MessageReader<ToggleOfflineMode>, mut state: ResMut<OfflineUiState>) {
    for _ in events.read() {
        state.0 = !state.0;
    }
}

fn setup_offline(world: &mut World, schedule: &mut Schedule) {
    world.insert_resource(OfflineUiState(true));
    schedule.add_systems(handle_offline);
}

fn project_offline(world: &mut World) -> OfflineUiState {
    *world.resource::<OfflineUiState>()
}

#[component]
pub fn CompareSessionsDemo() -> Element {
    let host = use_ecs_host::<CompareUiState, SelectComparePair>(setup_compare, project_compare);
    let selected_pair = host.state().0;
    let pairs: &[(usize, usize, &str)] = &[
        (0, 1, "Claude Code vs Codex"),
        (1, 2, "Codex vs Mistral Vibe"),
        (0, 3, "Claude Code vs Ollama (Local)"),
    ];
    let (lhs_idx, rhs_idx, _) = pairs[selected_pair % pairs.len()];
    let lhs = AGENTS[lhs_idx];
    let rhs = AGENTS[rhs_idx];

    rsx! {
        div { class: "flex flex-1 flex-col gap-3",
            div { class: "flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-surface/60 px-3 py-2",
                span { class: "font-mono text-xs font-medium text-text", "/compare-sessions" }
                div { class: "flex flex-wrap gap-1.5",
                    for (idx, (_, _, label)) in pairs.iter().enumerate() {
                        button {
                            r#type: "button",
                            class: if selected_pair == idx {
                                "cursor-pointer rounded-full bg-text px-2.5 py-0.5 text-[11px] font-medium text-bg"
                            } else {
                                "cursor-pointer rounded-full border border-border bg-bg px-2.5 py-0.5 text-[11px] text-text-muted hover:text-text"
                            },
                            onclick: {
                                let host = host.clone();
                                move |_| host.send(SelectComparePair(idx))
                            },
                            "{label}"
                        }
                    }
                }
            }

            div { class: "rounded-lg border border-border bg-code-bg px-3 py-2 text-xs text-text-muted",
                span { class: "font-mono text-text", "Prompt → " }
                "\"Propose the cleanest architecture to eliminate demo mocking across vmux.ai.\""
            }

            div { class: "grid flex-1 gap-3 sm:grid-cols-2",
                for (name, kind, _, reply) in [lhs, rhs] {
                    div { class: "flex flex-col gap-2 rounded-xl border border-border bg-bg p-3.5",
                        div { class: "flex items-center justify-between gap-2 border-b border-border pb-2",
                            span { class: "text-xs font-semibold text-text", "{name}" }
                            span { class: "rounded-full border border-border bg-surface px-2 py-0.5 font-mono text-[10px] text-text-muted",
                                "{kind}"
                            }
                        }
                        p { class: "text-xs leading-relaxed text-text-muted", "{reply}" }
                    }
                }
            }
        }
    }
}

#[component]
pub fn OfflineSpaceDemo() -> Element {
    let host = use_ecs_host::<OfflineUiState, ToggleOfflineMode>(setup_offline, project_offline);
    let offline_only = host.state().0;

    rsx! {
        div { class: "flex flex-1 flex-col gap-3",
            div { class: "flex items-center justify-between gap-2 rounded-lg border border-border bg-surface/60 px-3.5 py-2.5",
                div {
                    p { class: "text-xs font-semibold text-text", "Space: Private Audit" }
                    p { class: "text-[11px] text-text-muted",
                        if offline_only {
                            "Local-only active — cloud ACP providers are blocked"
                        } else {
                            "Standard Space — both cloud and local providers available"
                        }
                    }
                }
                button {
                    r#type: "button",
                    aria_pressed: if offline_only { "true" } else { "false" },
                    class: if offline_only {
                        "cursor-pointer rounded-full border border-border-strong bg-text px-3 py-1 text-xs font-medium text-bg"
                    } else {
                        "cursor-pointer rounded-full border border-border bg-bg px-3 py-1 text-xs font-medium text-text-muted hover:text-text"
                    },
                    onclick: {
                        let host = host.clone();
                        move |_| host.send(ToggleOfflineMode)
                    },
                    if offline_only { "🛡 Local-only: ON" } else { "🛡 Local-only: OFF" }
                }
            }

            div { class: "flex flex-1 flex-col divide-y divide-border overflow-hidden rounded-xl border border-border bg-bg",
                for (name, kind, is_local, _) in AGENTS {
                    {
                        let blocked = offline_only && !is_local;
                        rsx! {
                            div {
                                class: if blocked {
                                    "flex items-center justify-between gap-3 px-3.5 py-2.5 opacity-45"
                                } else {
                                    "flex items-center justify-between gap-3 px-3.5 py-2.5"
                                },
                                div { class: "min-w-0",
                                    p { class: "truncate text-xs font-medium text-text", "{name}" }
                                    p { class: "truncate font-mono text-[10px] text-text-muted", "{kind}" }
                                }
                                if blocked {
                                    span { class: "shrink-0 rounded-full border border-border bg-surface px-2 py-0.5 font-mono text-[10px] text-text-faint",
                                        "Blocked"
                                    }
                                } else if *is_local {
                                    span { class: "inline-flex shrink-0 items-center gap-1 rounded-full bg-emerald-500/15 px-2 py-0.5 font-mono text-[10px] font-medium text-emerald-600 dark:text-emerald-400",
                                        span { class: "h-1.5 w-1.5 rounded-full bg-emerald-500" }
                                        "Local"
                                    }
                                } else {
                                    span { class: "shrink-0 font-mono text-[10px] text-text-muted",
                                        "{t(\"demo-toolbar-run\")}"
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
