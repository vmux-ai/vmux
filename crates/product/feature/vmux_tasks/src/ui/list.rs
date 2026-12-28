use std::collections::BTreeMap;

use dioxus::prelude::*;
use vmux_ui::components::empty_state::EmptyState;
use vmux_ui::hooks::send;
use vmux_ui::i18n::translate;
use vmux_ui::icon::{LineIcon, LineIconView};

use crate::{
    TaskItem, TaskPriority, TaskStatus, TasksDeleteRequest, TasksFormOpenRequest,
    TasksLaunchSessionRequest, TasksSelectRequest, TasksUpdatePriorityRequest,
    TasksUpdateStatusRequest,
};

#[component]
pub(super) fn TasksListView(
    tasks: Vec<TaskItem>,
    selected_id: Option<String>,
    grouped_by_cycle: bool,
) -> Element {
    if tasks.is_empty() {
        return rsx! {
            EmptyState {
                icon: Some(LineIcon::Inbox),
                title: translate("tasks-empty"),
                action_label: Some(translate("tasks-new")),
                on_action: move |_| {
                    let _ = send(&TasksFormOpenRequest);
                },
                class: "min-h-0 flex-1".to_string(),
            }
        };
    }
    let mut groups: BTreeMap<String, Vec<TaskItem>> = BTreeMap::new();
    for task in tasks {
        let key = if grouped_by_cycle {
            if task.cycle.is_empty() {
                translate("tasks-unassigned-cycle")
            } else {
                task.cycle.clone()
            }
        } else {
            translate(match task.status {
                TaskStatus::Backlog => "tasks-status-backlog",
                TaskStatus::InProgress => "tasks-status-in-progress",
                TaskStatus::InReview => "tasks-status-in-review",
                TaskStatus::Done => "tasks-status-done",
            })
        };
        groups.entry(key).or_default().push(task);
    }

    rsx! {
        div { class: "min-h-0 flex-1 overflow-y-auto px-4 py-4",
            div { class: "mx-auto flex w-full max-w-5xl flex-col gap-4",
                for (group, items) in groups {
                    section {
                        key: "{group}",
                        class: "overflow-hidden rounded-xl border border-border/60 bg-card/45",
                        header { class: "flex items-center justify-between border-b border-border/50 px-3 py-2 text-xs font-semibold text-foreground",
                            span { "{group}" }
                            span { class: "text-[10px] tabular-nums text-muted-foreground", "{items.len()}" }
                        }
                        div { class: "divide-y divide-border/40",
                            for task in items {
                                TaskRowItem {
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

#[component]
fn TaskRowItem(task: TaskItem, selected: bool) -> Element {
    let select_id = task.id.clone();
    let status_id = task.id.clone();
    let priority_id = task.id.clone();
    let launch_id = task.id.clone();
    let delete_id = task.id.clone();
    let next_status = match task.status {
        TaskStatus::Backlog => TaskStatus::InProgress,
        TaskStatus::InProgress => TaskStatus::InReview,
        TaskStatus::InReview => TaskStatus::Done,
        TaskStatus::Done => TaskStatus::Backlog,
    };
    let next_priority = match task.priority {
        TaskPriority::Low => TaskPriority::Medium,
        TaskPriority::Medium => TaskPriority::High,
        TaskPriority::High => TaskPriority::Urgent,
        TaskPriority::Urgent => TaskPriority::Low,
    };
    let priority_label_id = match task.priority {
        TaskPriority::Urgent => "tasks-priority-urgent",
        TaskPriority::High => "tasks-priority-high",
        TaskPriority::Medium => "tasks-priority-medium",
        TaskPriority::Low => "tasks-priority-low",
    };
    let status_label_id = match task.status {
        TaskStatus::Backlog => "tasks-status-backlog",
        TaskStatus::InProgress => "tasks-status-in-progress",
        TaskStatus::InReview => "tasks-status-in-review",
        TaskStatus::Done => "tasks-status-done",
    };
    let row_class = if selected {
        "flex min-h-11 items-center gap-3 bg-foreground/[0.05] px-3 py-2"
    } else {
        "flex min-h-11 items-center gap-3 px-3 py-2 transition-colors hover:bg-foreground/[0.03]"
    };
    rsx! {
        div {
            class: "{row_class}",
            onclick: move |_| {
                let _ = send(&TasksSelectRequest { task_id: Some(select_id.clone()) });
            },
            span { class: "w-16 shrink-0 font-mono text-[11px] text-muted-foreground", "{task.id}" }
            span { class: "min-w-0 flex-1 truncate text-ui font-medium text-foreground", "{task.title}" }
            if !task.branch.is_empty() {
                span { class: "hidden rounded-full border border-border/60 bg-foreground/[0.04] px-2 py-0.5 font-mono text-[10px] text-muted-foreground sm:inline-flex", "{task.branch}" }
            }
            button {
                r#type: "button",
                class: "shrink-0 rounded-full border border-border/60 px-2 py-0.5 text-[10px] text-muted-foreground hover:border-border hover:text-foreground",
                onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
                onclick: move |event| {
                    event.stop_propagation();
                    let _ = send(&TasksUpdatePriorityRequest {
                        task_id: priority_id.clone(),
                        priority: next_priority,
                    });
                },
                {translate(priority_label_id)}
            }
            button {
                r#type: "button",
                class: "shrink-0 rounded-full border border-border/60 bg-foreground/[0.04] px-2 py-0.5 text-[10px] text-foreground/85 hover:bg-foreground/[0.08]",
                onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
                onclick: move |event| {
                    event.stop_propagation();
                    let _ = send(&TasksUpdateStatusRequest {
                        task_id: status_id.clone(),
                        status: next_status,
                    });
                },
                {translate(status_label_id)}
            }
            button {
                r#type: "button",
                class: "inline-flex shrink-0 items-center gap-1 rounded-md border border-border/60 bg-background px-2 py-1 text-[10px] font-medium text-foreground hover:bg-foreground/[0.06]",
                onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
                onclick: move |event| {
                    event.stop_propagation();
                    let _ = send(&TasksLaunchSessionRequest { task_id: launch_id.clone() });
                },
                LineIconView { icon: LineIcon::Play, class: "size-3".to_string() }
                {translate("tasks-start-session")}
            }
            button {
                r#type: "button",
                class: "flex size-6 shrink-0 items-center justify-center rounded-md text-muted-foreground hover:bg-destructive/10 hover:text-destructive",
                aria_label: translate("common-delete"),
                onkeydown: move |event: KeyboardEvent| event.stop_propagation(),
                onclick: move |event| {
                    event.stop_propagation();
                    let _ = send(&TasksDeleteRequest { task_id: delete_id.clone() });
                },
                LineIconView { icon: LineIcon::Trash, class: "size-3.5".to_string() }
            }
        }
    }
}
