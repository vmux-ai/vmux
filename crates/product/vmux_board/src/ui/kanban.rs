use dioxus::prelude::*;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::{
    PrCheckState, TaskItem, TaskPriority, TaskStatus, TasksLaunchSessionRequest,
    TasksSelectRequest, TasksUpdateStatusRequest,
};

#[component]
pub(super) fn TasksKanbanView(tasks: Vec<TaskItem>, selected_id: Option<String>) -> Element {
    rsx! {
        div { class: "grid min-h-0 flex-1 grid-cols-1 items-start gap-2.5 overflow-y-auto p-4 md:grid-cols-2 lg:grid-cols-4 lg:overflow-y-hidden",
            for status in TaskStatus::ALL {
                {
                    let column_tasks: Vec<TaskItem> = tasks
                        .iter()
                        .filter(|task| task.status == status)
                        .cloned()
                        .collect();
                    let count = column_tasks.len();
                    let label_id = match status {
                        TaskStatus::Backlog => "tasks-status-backlog",
                        TaskStatus::InProgress => "tasks-status-in-progress",
                        TaskStatus::InReview => "tasks-status-in-review",
                        TaskStatus::Done => "tasks-status-done",
                    };
                    rsx! {
                        section {
                            key: "{status}",
                            class: "flex max-h-full min-w-0 flex-col rounded-xl border border-border/60 bg-card/55",
                            header { class: "flex items-center justify-between gap-2 border-b border-border/50 px-3 py-2.5",
                                h2 { class: "text-xs font-semibold tracking-tight text-foreground", {translate(label_id)} }
                                span { class: "rounded-full border border-border/60 bg-background/70 px-2 py-0.5 text-[10px] tabular-nums text-muted-foreground", "{count}" }
                            }
                            div { class: "flex min-h-0 flex-1 flex-col gap-2 overflow-y-auto p-2.5",
                                for task in column_tasks {
                                    TaskCard {
                                        key: "{task.id}",
                                        selected: selected_id.as_deref() == Some(task.id.as_str()),
                                        task,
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

#[component]
fn TaskCard(task: TaskItem, selected: bool) -> Element {
    let select_id = task.id.clone();
    let launch_id = task.id.clone();
    let advance_id = task.id.clone();
    let next_status = match task.status {
        TaskStatus::Backlog => TaskStatus::InProgress,
        TaskStatus::InProgress => TaskStatus::InReview,
        TaskStatus::InReview => TaskStatus::Done,
        TaskStatus::Done => TaskStatus::Backlog,
    };
    let next_status_label_id = match next_status {
        TaskStatus::Backlog => "tasks-status-backlog",
        TaskStatus::InProgress => "tasks-status-in-progress",
        TaskStatus::InReview => "tasks-status-in-review",
        TaskStatus::Done => "tasks-status-done",
    };
    let priority_dot = match task.priority {
        TaskPriority::Urgent => "bg-destructive",
        TaskPriority::High => "bg-warning",
        TaskPriority::Medium => "bg-foreground/65",
        TaskPriority::Low => "bg-muted-foreground/40",
    };
    let card_class = if selected {
        "flex min-w-0 flex-col gap-2 rounded-lg border border-foreground/40 bg-background p-3 shadow-sm"
    } else {
        "flex min-w-0 flex-col gap-2 rounded-lg border border-border/60 bg-background/80 p-3 transition-colors hover:border-border"
    };
    rsx! {
        div {
            class: "{card_class}",
            onclick: move |_| {
                let _ = send(&TasksSelectRequest { task_id: Some(select_id.clone()) });
            },
            div { class: "flex min-w-0 items-center justify-between gap-2",
                div { class: "flex min-w-0 items-center gap-1.5 text-[10px] font-mono text-muted-foreground",
                    span { class: "size-1.5 shrink-0 rounded-full {priority_dot}" }
                    span { class: "shrink-0", "{task.id}" }
                    if !task.external_id.is_empty() {
                        span { class: "truncate rounded bg-foreground/[0.05] px-1 py-0.25", "{task.external_id}" }
                    }
                }
                if !task.cycle.is_empty() {
                    span { class: "min-w-0 truncate text-[10px] text-muted-foreground", "{task.cycle}" }
                }
            }
            div { class: "text-ui font-medium leading-snug text-foreground", "{task.title}" }
            if !task.description.is_empty() {
                div { class: "line-clamp-2 text-ui-xs text-muted-foreground", "{task.description}" }
            }
            if !task.labels.is_empty() {
                div { class: "flex flex-wrap items-center gap-1 text-[10px]",
                    for label in &task.labels {
                        span { class: "rounded-md bg-foreground/[0.05] px-1.5 py-0.5 font-mono text-muted-foreground",
                            "{label}"
                        }
                    }
                }
            }
            if !task.branch.is_empty() || !task.session_status.is_empty() || task.pr_checks != PrCheckState::None {
                div { class: "flex flex-wrap items-center gap-1.5 pt-0.5 text-[10px]",
                    if !task.branch.is_empty() {
                        span { class: "inline-flex items-center gap-1 rounded-full border border-border/60 bg-foreground/[0.04] px-1.5 py-0.5 font-mono text-muted-foreground",
                            LineIconView { icon: LineIcon::GitBranch, class: "size-2.5".to_string() }
                            "{task.branch}"
                        }
                    }
                    if !task.session_status.is_empty() {
                        span { class: "inline-flex items-center gap-1 rounded-full border border-border/60 bg-foreground/[0.05] px-1.5 py-0.5 text-foreground/85",
                            span { class: if task.session_status == "streaming" { "size-1.5 rounded-full bg-warning" } else if task.session_status == "errored" { "size-1.5 rounded-full bg-destructive" } else { "size-1.5 rounded-full bg-success" } }
                            "{task.session_status}"
                        }
                    }
                    if task.pr_checks != PrCheckState::None {
                        span {
                            class: match task.pr_checks {
                                PrCheckState::Passing => "rounded-full bg-success/15 px-1.5 py-0.5 text-success",
                                PrCheckState::Failing => "rounded-full bg-destructive/15 px-1.5 py-0.5 text-destructive",
                                _ => "rounded-full bg-foreground/[0.06] px-1.5 py-0.5 text-muted-foreground",
                            },
                            {match task.pr_checks {
                                PrCheckState::Passing => translate("tasks-checks-passing"),
                                PrCheckState::Failing => translate("tasks-checks-failing"),
                                _ => translate("tasks-checks-pending"),
                            }}
                        }
                    }
                }
            }
            div {
                class: "flex min-w-0 items-center justify-between gap-1.5 border-t border-border/40 pt-2",
                onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
                if task.status == TaskStatus::Done {
                    button {
                        r#type: "button",
                        class: "inline-flex min-w-0 items-center gap-1 rounded-md px-1.5 py-0.5 text-[10px] text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground",
                        onclick: move |event| {
                            event.stop_propagation();
                            let _ = send(&TasksUpdateStatusRequest {
                                task_id: advance_id.clone(),
                                status: TaskStatus::Backlog,
                            });
                        },
                        LineIconView { icon: LineIcon::RotateCcw, class: "size-3 shrink-0".to_string() }
                        span { class: "truncate", {translate("tasks-status-backlog")} }
                    }
                } else {
                    button {
                        r#type: "button",
                        class: "inline-flex min-w-0 items-center gap-1 truncate rounded-md px-1.5 py-0.5 text-[10px] font-medium text-foreground hover:bg-foreground/[0.06]",
                        onclick: move |event| {
                            event.stop_propagation();
                            let _ = send(&TasksLaunchSessionRequest { task_id: launch_id.clone() });
                        },
                        LineIconView { icon: LineIcon::Play, class: "size-3 shrink-0".to_string() }
                        span { class: "truncate", {translate("tasks-start-session")} }
                    }
                    button {
                        r#type: "button",
                        class: "inline-flex min-w-0 shrink-0 items-center gap-1 rounded-md px-1.5 py-0.5 text-[10px] text-muted-foreground hover:bg-foreground/[0.06] hover:text-foreground",
                        onclick: move |event| {
                            event.stop_propagation();
                            let _ = send(&TasksUpdateStatusRequest {
                                task_id: advance_id.clone(),
                                status: next_status,
                            });
                        },
                        span { class: "truncate", {translate(next_status_label_id)} }
                        LineIconView { icon: LineIcon::ChevronRight, class: "size-3 shrink-0".to_string() }
                    }
                }
            }
        }
    }
}
