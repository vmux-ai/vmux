use bevy_ecs::message::{Message, MessageReader};
use bevy_ecs::prelude::*;
use dioxus::prelude::*;

use super::ecs_bridge::use_ecs_host;
use crate::i18n::t;

#[derive(Component, Clone, PartialEq, Eq)]
struct SprintTask {
    id: &'static str,
    key: &'static str,
    title: &'static str,
    priority: &'static str,
    column: usize,
    order: usize,
}

#[derive(Resource, Default, Clone)]
struct LaunchedSession(Option<String>);

#[derive(Message, Clone)]
enum TasksUiEvent {
    MoveTask { id: &'static str, delta: isize },
    Launch(String),
    ClearLaunch,
}

#[derive(Clone, PartialEq, Eq)]
struct TasksUiState {
    tasks: Vec<SprintTask>,
    launched: Option<String>,
}

const TASK_COLUMNS: &[&str] = &["Backlog", "In Progress", "In Review", "Done"];

fn handle_tasks(
    mut events: MessageReader<TasksUiEvent>,
    mut tasks: Query<&mut SprintTask>,
    mut launched: ResMut<LaunchedSession>,
) {
    for event in events.read() {
        match event {
            TasksUiEvent::MoveTask { id, delta } => {
                for mut task in &mut tasks {
                    if task.id == *id {
                        task.column = (task.column as isize + *delta)
                            .clamp(0, (TASK_COLUMNS.len() - 1) as isize)
                            as usize;
                    }
                }
            }
            TasksUiEvent::Launch(msg) => launched.0 = Some(msg.clone()),
            TasksUiEvent::ClearLaunch => launched.0 = None,
        }
    }
}

fn setup_tasks(world: &mut World, schedule: &mut Schedule) {
    world.insert_resource(LaunchedSession::default());
    for (order, task) in [
        SprintTask {
            id: "t1",
            key: "VMX-741",
            title: "Preserve default pins in demo runner",
            priority: "High",
            column: 3,
            order: 0,
        },
        SprintTask {
            id: "t2",
            key: "VMX-742",
            title: "Add browser_click & scroll steps",
            priority: "High",
            column: 2,
            order: 1,
        },
        SprintTask {
            id: "t3",
            key: "VMX-743",
            title: "Embed interactive UI demos",
            priority: "Medium",
            column: 1,
            order: 2,
        },
        SprintTask {
            id: "t4",
            key: "VMX-744",
            title: "Record live /note Knowledge flow",
            priority: "Medium",
            column: 0,
            order: 3,
        },
    ]
    .into_iter()
    .enumerate()
    {
        world.spawn(SprintTask { order, ..task });
    }
    schedule.add_systems(handle_tasks);
}

fn project_tasks(world: &mut World) -> TasksUiState {
    let launched = world.resource::<LaunchedSession>().0.clone();
    let mut query = world.query::<&SprintTask>();
    let mut tasks: Vec<SprintTask> = query.iter(world).cloned().collect();
    tasks.sort_by_key(|t| t.order);
    TasksUiState { tasks, launched }
}

#[component]
pub fn TasksBoardDemo() -> Element {
    let host = use_ecs_host::<TasksUiState, TasksUiEvent>(setup_tasks, project_tasks);
    let state = host.state();

    rsx! {
        div { class: "flex flex-1 flex-col gap-3",
            div { class: "flex flex-wrap items-center justify-between gap-2 rounded-lg border border-border bg-surface/60 px-3 py-1.5 text-xs",
                span { class: "font-mono text-[11px] text-text-muted", "vmux://tasks/" }
                if let Some(session_msg) = state.launched {
                    div { class: "flex items-center gap-2 text-[11px] text-emerald-600 dark:text-emerald-400",
                        span { class: "font-mono", "✦ {session_msg}" }
                        button {
                            r#type: "button",
                            class: "cursor-pointer text-[10px] text-text underline",
                            onclick: {
                                let host = host.clone();
                                move |_| host.send(TasksUiEvent::ClearLaunch)
                            },
                            "{t(\"demo-interactive-reset\")}"
                        }
                    }
                } else {
                    span { class: "font-mono text-[10px] text-text-faint", "Markdown · Git worktrees" }
                }
            }

            div { class: "grid flex-1 gap-2 sm:grid-cols-2 xl:grid-cols-4",
                for (col_idx, col_name) in TASK_COLUMNS.iter().enumerate() {
                    {
                        let col_tasks: Vec<SprintTask> = state
                            .tasks
                            .iter()
                            .filter(|item| item.column == col_idx)
                            .cloned()
                            .collect();
                        rsx! {
                            section {
                                key: "{col_name}",
                                class: "flex flex-col rounded-xl border border-border bg-surface/50",
                                header { class: "flex items-center justify-between border-b border-border px-2.5 py-2",
                                    h3 { class: "truncate text-[11px] font-semibold text-text", "{col_name}" }
                                    span { class: "rounded-full border border-border bg-bg px-1.5 font-mono text-[10px] text-text-muted",
                                        "{col_tasks.len()}"
                                    }
                                }
                                div { class: "flex flex-1 flex-col gap-2 p-2",
                                    for card in col_tasks {
                                        {
                                            let card_id = card.id;
                                            let launch_label = format!("Worktree {} started", card.key.to_ascii_lowercase());
                                            rsx! {
                                                div {
                                                    key: "{card.id}",
                                                    class: "flex flex-col gap-1.5 rounded-lg border border-border bg-bg p-2.5",
                                                    div { class: "flex items-center justify-between gap-1",
                                                        span { class: "font-mono text-[10px] text-text-faint", "{card.key}" }
                                                        span { class: "rounded-full border border-border bg-surface px-1.5 py-0.25 text-[9px] text-text-muted",
                                                            "{card.priority}"
                                                        }
                                                    }
                                                    p { class: "text-[11px] font-medium leading-snug text-text", "{card.title}" }
                                                    div { class: "flex items-center justify-between gap-1 pt-1",
                                                        button {
                                                            r#type: "button",
                                                            class: "cursor-pointer rounded border border-border bg-surface px-1.5 py-0.5 font-mono text-[9px] font-medium text-text hover:bg-text hover:text-bg",
                                                            onclick: {
                                                                let host = host.clone();
                                                                let label = launch_label.clone();
                                                                move |_| host.send(TasksUiEvent::Launch(label.clone()))
                                                            },
                                                            "▶ {t(\"demo-toolbar-run\")}"
                                                        }
                                                        div { class: "flex items-center gap-0.5",
                                                            if col_idx > 0 {
                                                                button {
                                                                    r#type: "button",
                                                                    class: "cursor-pointer rounded border border-border px-1 py-0.25 text-[10px] text-text-muted hover:text-text",
                                                                    aria_label: "Move left",
                                                                    onclick: {
                                                                        let host = host.clone();
                                                                        move |_| host.send(TasksUiEvent::MoveTask { id: card_id, delta: -1 })
                                                                    },
                                                                    "←"
                                                                }
                                                            }
                                                            if col_idx + 1 < TASK_COLUMNS.len() {
                                                                button {
                                                                    r#type: "button",
                                                                    class: "cursor-pointer rounded border border-border px-1 py-0.25 text-[10px] text-text-muted hover:text-text",
                                                                    aria_label: "Move right",
                                                                    onclick: {
                                                                        let host = host.clone();
                                                                        move |_| host.send(TasksUiEvent::MoveTask { id: card_id, delta: 1 })
                                                                    },
                                                                    "→"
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
                    }
                }
            }
        }
    }
}
