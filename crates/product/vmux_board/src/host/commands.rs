use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_ecs::UiEvent;
use vmux_manifest::command::{CommandBindingPlugin, CommandDispatch};

use crate::{
    TaskPriority, TaskStatus, TaskViewMode, TasksFormCloseRequest, TasksFormOpenRequest,
    TasksLaunchSessionRequest, TasksRefreshRequest, TasksSelectRequest, TasksUpdatePriorityRequest,
    TasksUpdateStatusRequest, TasksViewModeRequest,
};

use super::board::TasksBoard;

pub(super) struct CommandsPlugin;

impl Plugin for CommandsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(CommandBindingPlugin {
            registrations: &[
                TasksNewBinding::COMMAND_BINDING,
                TasksCycleStatusBinding::COMMAND_BINDING,
                TasksCyclePriorityBinding::COMMAND_BINDING,
                TasksLaunchSessionBinding::COMMAND_BINDING,
                TasksViewModeBinding::COMMAND_BINDING,
                TasksSelectNextBinding::COMMAND_BINDING,
                TasksSelectPreviousBinding::COMMAND_BINDING,
                TasksRefreshBinding::COMMAND_BINDING,
                TasksFormCloseBinding::COMMAND_BINDING,
            ],
        })
        .add_observer(new_task)
        .add_observer(cycle_status)
        .add_observer(cycle_priority)
        .add_observer(launch_session)
        .add_observer(set_view_mode)
        .add_observer(select_step)
        .add_observer(refresh)
        .add_observer(close_form);
    }
}

#[vmux_manifest::command::command]
struct TasksNewBinding;

#[vmux_manifest::command::command]
struct TasksCycleStatusBinding;

#[vmux_manifest::command::command]
struct TasksCyclePriorityBinding;

#[vmux_manifest::command::command]
struct TasksLaunchSessionBinding;

#[vmux_manifest::command::command(binding)]
#[derive(Component)]
struct TasksViewModeBinding(TaskViewMode);

impl TryFrom<&str> for TasksViewModeBinding {
    type Error = ();

    fn try_from(id: &str) -> Result<Self, Self::Error> {
        match id {
            "tasks_view_kanban" => Ok(Self(TaskViewMode::Kanban)),
            "tasks_view_list" => Ok(Self(TaskViewMode::List)),
            "tasks_view_cycle" => Ok(Self(TaskViewMode::Cycle)),
            _ => Err(()),
        }
    }
}

#[vmux_manifest::command::command]
struct TasksSelectNextBinding;

#[vmux_manifest::command::command]
struct TasksSelectPreviousBinding;

#[vmux_manifest::command::command]
struct TasksRefreshBinding;

#[vmux_manifest::command::command]
struct TasksFormCloseBinding;

fn new_task(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<TasksNewBinding>>,
    boards: Query<&TasksBoard>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(board) = boards.get(page) else {
        return;
    };
    if board.form.open {
        return;
    }
    commands.trigger(UiEvent {
        page,
        payload: TasksFormOpenRequest,
    });
}

fn cycle_status(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<TasksCycleStatusBinding>>,
    boards: Query<&TasksBoard>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(board) = boards.get(page) else {
        return;
    };
    if board.form.open {
        return;
    }
    let mut visible = board.tasks.iter().filter(|task| {
        board
            .active_cycle
            .as_ref()
            .is_none_or(|cycle| &task.cycle == cycle)
    });
    let first = visible.next();
    let selected = board
        .selected_id
        .as_deref()
        .and_then(|id| first.into_iter().chain(visible).find(|task| task.id == id))
        .or(first);
    let Some(task) = selected else {
        return;
    };
    let next_status = match task.status {
        TaskStatus::Backlog => TaskStatus::InProgress,
        TaskStatus::InProgress => TaskStatus::InReview,
        TaskStatus::InReview => TaskStatus::Done,
        TaskStatus::Done => TaskStatus::Backlog,
    };
    commands.trigger(UiEvent {
        page,
        payload: TasksUpdateStatusRequest {
            task_id: task.id.clone(),
            status: next_status,
        },
    });
}

fn cycle_priority(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<TasksCyclePriorityBinding>>,
    boards: Query<&TasksBoard>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(board) = boards.get(page) else {
        return;
    };
    if board.form.open {
        return;
    }
    let mut visible = board.tasks.iter().filter(|task| {
        board
            .active_cycle
            .as_ref()
            .is_none_or(|cycle| &task.cycle == cycle)
    });
    let first = visible.next();
    let selected = board
        .selected_id
        .as_deref()
        .and_then(|id| first.into_iter().chain(visible).find(|task| task.id == id))
        .or(first);
    let Some(task) = selected else {
        return;
    };
    let next_priority = match task.priority {
        TaskPriority::Low => TaskPriority::Medium,
        TaskPriority::Medium => TaskPriority::High,
        TaskPriority::High => TaskPriority::Urgent,
        TaskPriority::Urgent => TaskPriority::Low,
    };
    commands.trigger(UiEvent {
        page,
        payload: TasksUpdatePriorityRequest {
            task_id: task.id.clone(),
            priority: next_priority,
        },
    });
}

fn launch_session(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<TasksLaunchSessionBinding>>,
    boards: Query<&TasksBoard>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(board) = boards.get(page) else {
        return;
    };
    if board.form.open {
        return;
    }
    let mut visible = board.tasks.iter().filter(|task| {
        board
            .active_cycle
            .as_ref()
            .is_none_or(|cycle| &task.cycle == cycle)
    });
    let first = visible.next();
    let selected = board
        .selected_id
        .as_deref()
        .and_then(|id| first.into_iter().chain(visible).find(|task| task.id == id))
        .or(first);
    let Some(task) = selected else {
        return;
    };
    commands.trigger(UiEvent {
        page,
        payload: TasksLaunchSessionRequest {
            task_id: task.id.clone(),
        },
    });
}

fn set_view_mode(
    trigger: On<CommandDispatch>,
    bindings: Query<&TasksViewModeBinding>,
    boards: Query<&TasksBoard>,
    mut commands: Commands,
) {
    let Ok(binding) = bindings.get(trigger.event_target()) else {
        return;
    };
    let page = trigger.event().invocation.caller;
    let Ok(board) = boards.get(page) else {
        return;
    };
    if board.form.open {
        return;
    }
    commands.trigger(UiEvent {
        page,
        payload: TasksViewModeRequest { mode: binding.0 },
    });
}

fn select_step(
    trigger: On<CommandDispatch>,
    next: Query<(), With<TasksSelectNextBinding>>,
    previous: Query<(), With<TasksSelectPreviousBinding>>,
    boards: Query<&TasksBoard>,
    mut commands: Commands,
) {
    let target = trigger.event_target();
    let forward = if next.contains(target) {
        true
    } else if previous.contains(target) {
        false
    } else {
        return;
    };
    let page = trigger.event().invocation.caller;
    let Ok(board) = boards.get(page) else {
        return;
    };
    if board.form.open {
        return;
    }
    let visible = board
        .tasks
        .iter()
        .filter(|task| {
            board
                .active_cycle
                .as_ref()
                .is_none_or(|cycle| &task.cycle == cycle)
        })
        .collect::<Vec<_>>();
    let Some(current) = board
        .selected_id
        .as_deref()
        .and_then(|id| visible.iter().position(|task| task.id == id))
        .or_else(|| (!visible.is_empty()).then_some(0))
    else {
        return;
    };
    let next_index = if forward {
        current
            .checked_add(1)
            .filter(|index| *index < visible.len())
    } else {
        current.checked_sub(1)
    };
    let Some(task) = next_index.and_then(|index| visible.get(index)) else {
        return;
    };
    commands.trigger(UiEvent {
        page,
        payload: TasksSelectRequest {
            task_id: Some(task.id.clone()),
        },
    });
}

fn refresh(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<TasksRefreshBinding>>,
    boards: Query<&TasksBoard>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(board) = boards.get(page) else {
        return;
    };
    if board.form.open {
        return;
    }
    commands.trigger(UiEvent {
        page,
        payload: TasksRefreshRequest { root: None },
    });
}

fn close_form(
    trigger: On<CommandDispatch>,
    bindings: Query<(), With<TasksFormCloseBinding>>,
    boards: Query<&TasksBoard>,
    mut commands: Commands,
) {
    if !bindings.contains(trigger.event_target()) {
        return;
    }
    let page = trigger.event().invocation.caller;
    let Ok(board) = boards.get(page) else {
        return;
    };
    if !board.form.open {
        return;
    }
    commands.trigger(UiEvent {
        page,
        payload: TasksFormCloseRequest,
    });
}
