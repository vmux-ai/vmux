use std::collections::HashMap;
use std::path::PathBuf;

use bevy::prelude::{Add, App, Commands, Component, Entity, EntityEvent, On, Plugin, Query, Res};
use bevy::time::Time;
use bevy_cef::prelude::UiInput;
use vmux_api::command_bar::PromptRequest;
use vmux_ecs::{UiState, UiStatePlugin};

use crate::driver::TasksIo;
use crate::{
    TaskFormState, TaskItem, TaskStatus, TaskViewMode, TasksCreateRequest, TasksDeleteRequest,
    TasksFilterCycleRequest, TasksFormCloseRequest, TasksFormOpenRequest, TasksFormSubmitRequest,
    TasksFormUpdateRequest, TasksLaunchSessionRequest, TasksRefreshRequest, TasksSelectRequest,
    TasksUiState, TasksUpdatePriorityRequest, TasksUpdateStatusRequest, TasksViewModeRequest,
};

pub(super) struct BoardPlugin;

impl Plugin for BoardPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiStatePlugin::<TasksUiState>::default())
            .add_observer(on_add)
            .add_observer(on_refresh)
            .add_observer(on_view_mode)
            .add_observer(on_select)
            .add_observer(on_filter_cycle)
            .add_observer(on_form_open)
            .add_observer(on_form_update)
            .add_observer(on_form_close)
            .add_observer(on_form_submit)
            .add_observer(on_create)
            .add_observer(on_update_status)
            .add_observer(on_update_priority)
            .add_observer(on_delete)
            .add_observer(on_launch_session);
    }
}

#[derive(Component)]
#[require(UiState<TasksUiState>)]
pub(crate) struct TasksBoard {
    pub(super) root: PathBuf,
    pub(super) view_mode: TaskViewMode,
    pub(super) active_cycle: Option<String>,
    pub(super) selected_id: Option<String>,
    pub(super) tasks: Vec<TaskItem>,
    pub(super) starting_since: HashMap<String, f64>,
    pub(super) form: TaskFormState,
    pub(super) error: Option<String>,
    pub(super) dirty: bool,
}

impl Default for TasksBoard {
    fn default() -> Self {
        Self {
            root: TasksIo::default_root(),
            view_mode: TaskViewMode::Kanban,
            active_cycle: None,
            selected_id: None,
            tasks: Vec::new(),
            starting_since: HashMap::new(),
            form: TaskFormState::default(),
            error: None,
            dirty: true,
        }
    }
}

fn on_add(trigger: On<Add<TasksBoard>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event_target()) else {
        return;
    };
    board.tasks = TasksIo::list(&board.root);
    board.selected_id = board.tasks.first().map(|task| task.id.clone());
    board.dirty = true;
}

fn on_refresh(trigger: On<UiInput<TasksRefreshRequest>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event().webview) else {
        return;
    };
    if let Some(root) = &trigger.event().payload.root
        && !root.trim().is_empty()
    {
        board.root = PathBuf::from(root.trim());
    }
    board.tasks = TasksIo::list(&board.root);
    if !board
        .selected_id
        .as_ref()
        .is_some_and(|id| board.tasks.iter().any(|task| &task.id == id))
    {
        board.selected_id = board.tasks.first().map(|task| task.id.clone());
    }
    board.error = None;
    board.dirty = true;
}

fn on_view_mode(trigger: On<UiInput<TasksViewModeRequest>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event().webview) else {
        return;
    };
    board.view_mode = trigger.event().payload.mode;
    board.dirty = true;
}

fn on_select(trigger: On<UiInput<TasksSelectRequest>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event().webview) else {
        return;
    };
    board
        .selected_id
        .clone_from(&trigger.event().payload.task_id);
    board.dirty = true;
}

fn on_filter_cycle(
    trigger: On<UiInput<TasksFilterCycleRequest>>,
    mut boards: Query<&mut TasksBoard>,
) {
    let Ok(mut board) = boards.get_mut(trigger.event().webview) else {
        return;
    };
    board
        .active_cycle
        .clone_from(&trigger.event().payload.cycle);
    board.dirty = true;
}

fn on_form_open(trigger: On<UiInput<TasksFormOpenRequest>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event().webview) else {
        return;
    };
    board.form.open = !board.form.open;
    if board.form.open
        && let Some(cycle) = board.active_cycle.clone()
    {
        board.form.cycle = cycle;
    }
    board.dirty = true;
}

fn on_form_update(
    trigger: On<UiInput<TasksFormUpdateRequest>>,
    mut boards: Query<&mut TasksBoard>,
) {
    let Ok(mut board) = boards.get_mut(trigger.event().webview) else {
        return;
    };
    let req = &trigger.event().payload;
    board.form.title.clone_from(&req.title);
    board.form.description.clone_from(&req.description);
    board.form.priority = req.priority;
    board.form.cycle.clone_from(&req.cycle);
    board.dirty = true;
}

fn on_form_close(trigger: On<UiInput<TasksFormCloseRequest>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event().webview) else {
        return;
    };
    board.form.open = false;
    board.dirty = true;
}

fn on_form_submit(
    trigger: On<UiInput<TasksFormSubmitRequest>>,
    mut boards: Query<&mut TasksBoard>,
    mut commands: Commands,
) {
    let entity = trigger.event().webview;
    let Ok(mut board) = boards.get_mut(entity) else {
        return;
    };
    let title = board.form.title.trim().to_string();
    if title.is_empty() {
        return;
    }
    let req = TasksCreateRequest {
        title,
        priority: board.form.priority,
        cycle: board.form.cycle.clone(),
        description: board.form.description.clone(),
    };
    board.form = TaskFormState::default();
    board.dirty = true;
    commands.trigger(UiInput {
        webview: entity,
        payload: req,
    });
}

fn on_create(trigger: On<UiInput<TasksCreateRequest>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event().webview) else {
        return;
    };
    let req = &trigger.event().payload;
    let title = req.title.trim();
    if title.is_empty() {
        return;
    }
    let mut next_num: u64 = board
        .tasks
        .iter()
        .filter_map(|task| {
            task.id
                .rsplit('-')
                .next()
                .and_then(|part| part.parse::<u64>().ok())
                .filter(|&num| num < u64::MAX)
        })
        .max()
        .unwrap_or(0)
        .checked_add(1)
        .unwrap_or(1);
    while board
        .tasks
        .iter()
        .any(|task| task.id.eq_ignore_ascii_case(&format!("TSK-{next_num}")))
    {
        next_num = next_num.checked_add(1).unwrap_or(1);
    }
    let id = format!("TSK-{next_num}");
    let cycle = if req.cycle.trim().is_empty() {
        board
            .active_cycle
            .clone()
            .unwrap_or_else(|| "Sprint 1".to_string())
    } else {
        req.cycle.trim().to_string()
    };
    let task = TaskItem {
        id: id.clone(),
        title: title.to_string(),
        status: TaskStatus::Backlog,
        priority: req.priority,
        cycle,
        description: req.description.trim().to_string(),
        ..Default::default()
    };
    match TasksIo::write(&board.root, &task) {
        Ok(()) => {
            board.tasks.push(task);
            board.selected_id = Some(id);
            board.error = None;
        }
        Err(error) => {
            board.error = Some(error);
        }
    }
    board.dirty = true;
}

fn on_update_status(
    trigger: On<UiInput<TasksUpdateStatusRequest>>,
    mut boards: Query<&mut TasksBoard>,
) {
    let Ok(mut board) = boards.get_mut(trigger.event().webview) else {
        return;
    };
    let req = &trigger.event().payload;
    let Some(index) = board.tasks.iter().position(|task| task.id == req.task_id) else {
        return;
    };
    let previous = board.tasks[index].status;
    board.tasks[index].status = req.status;
    if let Err(error) = TasksIo::write(&board.root, &board.tasks[index]) {
        board.tasks[index].status = previous;
        board.error = Some(error);
    } else {
        board.error = None;
    }
    board.dirty = true;
}

fn on_update_priority(
    trigger: On<UiInput<TasksUpdatePriorityRequest>>,
    mut boards: Query<&mut TasksBoard>,
) {
    let Ok(mut board) = boards.get_mut(trigger.event().webview) else {
        return;
    };
    let req = &trigger.event().payload;
    let Some(index) = board.tasks.iter().position(|task| task.id == req.task_id) else {
        return;
    };
    let previous = board.tasks[index].priority;
    board.tasks[index].priority = req.priority;
    if let Err(error) = TasksIo::write(&board.root, &board.tasks[index]) {
        board.tasks[index].priority = previous;
        board.error = Some(error);
    } else {
        board.error = None;
    }
    board.dirty = true;
}

fn on_delete(trigger: On<UiInput<TasksDeleteRequest>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event().webview) else {
        return;
    };
    let id = &trigger.event().payload.task_id;
    if !board.tasks.iter().any(|task| &task.id == id) {
        return;
    }
    match TasksIo::delete(&board.root, id) {
        Ok(()) => {
            board.tasks.retain(|task| &task.id != id);
            if board.selected_id.as_deref() == Some(id.as_str()) {
                board.selected_id = board.tasks.first().map(|task| task.id.clone());
            }
            board.error = None;
        }
        Err(error) => {
            board.error = Some(error);
        }
    }
    board.dirty = true;
}

fn on_launch_session(
    trigger: On<UiInput<TasksLaunchSessionRequest>>,
    mut boards: Query<&mut TasksBoard>,
    time: Option<Res<Time>>,
    mut commands: Commands,
) {
    let entity: Entity = trigger.event().webview;
    let Ok(mut board) = boards.get_mut(entity) else {
        return;
    };
    let task_id = &trigger.event().payload.task_id;
    let Some(index) = board.tasks.iter().position(|task| &task.id == task_id) else {
        return;
    };
    if board.tasks[index].status == TaskStatus::Backlog {
        board.tasks[index].status = TaskStatus::InProgress;
    }
    if board.tasks[index].branch.is_empty() {
        board.tasks[index].branch = board.tasks[index].id.to_ascii_lowercase();
    }
    board.tasks[index].session_id.clear();
    board.tasks[index].session_status = "starting".to_string();
    let task = board.tasks[index].clone();
    let now = time.as_deref().map_or(0.0, Time::elapsed_secs_f64);
    board.starting_since.insert(task.id.clone(), now);
    let _ = TasksIo::write(&board.root, &task);
    board.dirty = true;
    let prompt = if task.description.is_empty() {
        format!(
            "Work on task {} ({}) on isolated git worktree branch `{}`.",
            task.id, task.title, task.branch
        )
    } else {
        format!(
            "Work on task {} ({}) on isolated git worktree branch `{}`.\n\n{}",
            task.id, task.title, task.branch, task.description
        )
    };
    commands.trigger(UiInput {
        webview: entity,
        payload: PromptRequest {
            text: prompt,
            target_url: None,
            attachments: Vec::new(),
        },
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TaskPriority;

    #[test]
    fn creates_updates_launches_and_deletes_tasks_in_markdown_store() {
        let dir = tempfile::tempdir().unwrap();
        let mut app = App::new();
        app.add_plugins((bevy::prelude::MinimalPlugins, BoardPlugin));
        let entity = app
            .world_mut()
            .spawn(TasksBoard {
                root: dir.path().to_path_buf(),
                ..Default::default()
            })
            .id();

        app.world_mut().trigger(UiInput {
            webview: entity,
            payload: TasksCreateRequest {
                title: "Ship vmux://tasks/".into(),
                priority: TaskPriority::High,
                cycle: "Sprint 1".into(),
                description: "Build local sprint board".into(),
            },
        });
        app.update();

        let board = app.world().get::<TasksBoard>(entity).unwrap();
        assert_eq!(board.tasks.len(), 1);
        assert_eq!(board.tasks[0].id, "TSK-1");
        assert_eq!(board.tasks[0].status, TaskStatus::Backlog);

        app.world_mut().trigger(UiInput {
            webview: entity,
            payload: TasksLaunchSessionRequest {
                task_id: "TSK-1".into(),
            },
        });
        app.update();

        let board = app.world().get::<TasksBoard>(entity).unwrap();
        assert_eq!(board.tasks[0].status, TaskStatus::InProgress);
        assert_eq!(board.tasks[0].branch, "tsk-1");

        let reloaded = TasksIo::list(dir.path());
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0].status, TaskStatus::InProgress);
        assert_eq!(reloaded[0].branch, "tsk-1");

        app.world_mut().trigger(UiInput {
            webview: entity,
            payload: TasksDeleteRequest {
                task_id: "TSK-1".into(),
            },
        });
        app.update();
        assert!(TasksIo::list(dir.path()).is_empty());
    }

    #[test]
    fn rejects_traversal_task_ids_on_write_delete_and_parse() {
        let dir = tempfile::tempdir().unwrap();
        let outside = dir.path().join("outside.md");
        std::fs::write(&outside, "keep").unwrap();
        assert!(TasksIo::delete(dir.path(), "../../outside").is_err());
        assert!(outside.exists());
        assert!(
            TasksIo::write(
                dir.path(),
                &TaskItem {
                    id: "../escape".into(),
                    title: "bad".into(),
                    ..Default::default()
                }
            )
            .is_err()
        );
        let parsed = TaskItem::try_from(("TSK-7", "---\nid: ../escape\ntitle: ok\n---\nbody"))
            .expect("falls back to safe id");
        assert_eq!(parsed.id, "TSK-7");
        assert!(TaskItem::try_from(("../escape", "body")).is_err());
    }
}
