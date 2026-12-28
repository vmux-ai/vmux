use std::collections::HashMap;
use std::env;
use std::path::PathBuf;

use crate::platform::{TaskDeleted, TaskList, TaskWritten};
use crate::{
    TaskFormState, TaskItem, TaskStatus, TaskViewMode, TasksCreateRequest, TasksDeleteRequest,
    TasksFilterCycleRequest, TasksFormCloseRequest, TasksFormOpenRequest, TasksFormSubmitRequest,
    TasksFormUpdateRequest, TasksLaunchSessionRequest, TasksRefreshRequest, TasksSelectRequest,
    TasksUiState, TasksUpdatePriorityRequest, TasksUpdateStatusRequest, TasksViewModeRequest,
};
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::{
    Add, Commands, Component, Entity, EntityEvent, MessageWriter, On, Query, Res,
};
use bevy_time::Time;
use vmux_api::command_bar::PromptRequest;
use vmux_ecs::{
    ArchiveItem, ClearSelection, CollectionSelectionPlugin, RecordUndo, SelectSingle, Selection,
    UiEvent, UiState, UiStatePlugin,
};

use super::undo::{DeletedTask, TasksUndoPlugin};
use super::view_prefs::{PageViewPrefsPlugin, SetViewFilter};

pub(super) struct BoardPlugin;

impl Plugin for BoardPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            UiStatePlugin::<TasksUiState>::default(),
            CollectionSelectionPlugin::<String>::default(),
            PageViewPrefsPlugin,
            TasksUndoPlugin,
        ))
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
#[require(UiState<TasksUiState>, Selection<String>)]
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
            root: env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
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
    board.tasks = TaskList::from(board.root.as_path()).0;
    board.selected_id = [
        TaskStatus::InProgress,
        TaskStatus::InReview,
        TaskStatus::Backlog,
    ]
    .into_iter()
    .find_map(|status| board.tasks.iter().find(|task| task.status == status))
    .or_else(|| board.tasks.first())
    .map(|task| task.id.clone());
    board.dirty = true;
}

fn on_refresh(trigger: On<UiEvent<TasksRefreshRequest>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event_target()) else {
        return;
    };
    if let Some(root) = &trigger.event().payload.root
        && !root.trim().is_empty()
    {
        board.root = PathBuf::from(root.trim());
    }
    board.tasks = TaskList::from(board.root.as_path()).0;
    if !board
        .selected_id
        .as_ref()
        .is_some_and(|id| board.tasks.iter().any(|task| &task.id == id))
    {
        board.selected_id = [
            TaskStatus::InProgress,
            TaskStatus::InReview,
            TaskStatus::Backlog,
        ]
        .into_iter()
        .find_map(|status| board.tasks.iter().find(|task| task.status == status))
        .or_else(|| board.tasks.first())
        .map(|task| task.id.clone());
    }
    board.error = None;
    board.dirty = true;
}

fn on_view_mode(trigger: On<UiEvent<TasksViewModeRequest>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event_target()) else {
        return;
    };
    board.view_mode = trigger.event().payload.mode;
    board.dirty = true;
}

fn on_select(
    trigger: On<UiEvent<TasksSelectRequest>>,
    mut boards: Query<&mut TasksBoard>,
    mut select_single: MessageWriter<SelectSingle<String>>,
    mut clear_selection: MessageWriter<ClearSelection<String>>,
) {
    let target = trigger.event_target();
    let Ok(mut board) = boards.get_mut(target) else {
        return;
    };
    board
        .selected_id
        .clone_from(&trigger.event().payload.task_id);
    match &board.selected_id {
        Some(id) => {
            select_single.write(SelectSingle {
                target,
                id: id.clone(),
            });
        }
        None => {
            clear_selection.write(ClearSelection::from(target));
        }
    }
    board.dirty = true;
}

fn on_filter_cycle(
    trigger: On<UiEvent<TasksFilterCycleRequest>>,
    mut boards: Query<&mut TasksBoard>,
    mut set_filter: MessageWriter<SetViewFilter>,
) {
    let Ok(mut board) = boards.get_mut(trigger.event_target()) else {
        return;
    };
    board
        .active_cycle
        .clone_from(&trigger.event().payload.cycle);
    set_filter.write(SetViewFilter {
        view_id: "tasks".to_string(),
        filter: board.active_cycle.clone(),
    });
    board.dirty = true;
}

fn on_form_open(trigger: On<UiEvent<TasksFormOpenRequest>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event_target()) else {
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
    trigger: On<UiEvent<TasksFormUpdateRequest>>,
    mut boards: Query<&mut TasksBoard>,
) {
    let Ok(mut board) = boards.get_mut(trigger.event_target()) else {
        return;
    };
    let req = &trigger.event().payload;
    board.form.title.clone_from(&req.title);
    board.form.description.clone_from(&req.description);
    board.form.priority = req.priority;
    board.form.cycle.clone_from(&req.cycle);
    board.dirty = true;
}

fn on_form_close(trigger: On<UiEvent<TasksFormCloseRequest>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event_target()) else {
        return;
    };
    board.form.open = false;
    board.dirty = true;
}

fn on_form_submit(
    trigger: On<UiEvent<TasksFormSubmitRequest>>,
    mut boards: Query<&mut TasksBoard>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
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
    commands.trigger(UiEvent {
        page: entity,
        payload: req,
    });
}

fn on_create(trigger: On<UiEvent<TasksCreateRequest>>, mut boards: Query<&mut TasksBoard>) {
    let Ok(mut board) = boards.get_mut(trigger.event_target()) else {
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
    match TaskWritten::try_from((board.root.as_path(), &task)) {
        Ok(_) => {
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
    trigger: On<UiEvent<TasksUpdateStatusRequest>>,
    mut boards: Query<&mut TasksBoard>,
) {
    let Ok(mut board) = boards.get_mut(trigger.event_target()) else {
        return;
    };
    let req = &trigger.event().payload;
    let Some(index) = board.tasks.iter().position(|task| task.id == req.task_id) else {
        return;
    };
    let previous = board.tasks[index].status;
    board.tasks[index].status = req.status;
    if let Err(error) = TaskWritten::try_from((board.root.as_path(), &board.tasks[index])) {
        board.tasks[index].status = previous;
        board.error = Some(error);
    } else {
        board.error = None;
    }
    board.dirty = true;
}

fn on_update_priority(
    trigger: On<UiEvent<TasksUpdatePriorityRequest>>,
    mut boards: Query<&mut TasksBoard>,
) {
    let Ok(mut board) = boards.get_mut(trigger.event_target()) else {
        return;
    };
    let req = &trigger.event().payload;
    let Some(index) = board.tasks.iter().position(|task| task.id == req.task_id) else {
        return;
    };
    let previous = board.tasks[index].priority;
    board.tasks[index].priority = req.priority;
    if let Err(error) = TaskWritten::try_from((board.root.as_path(), &board.tasks[index])) {
        board.tasks[index].priority = previous;
        board.error = Some(error);
    } else {
        board.error = None;
    }
    board.dirty = true;
}

fn on_delete(
    trigger: On<UiEvent<TasksDeleteRequest>>,
    mut boards: Query<&mut TasksBoard>,
    mut undo: MessageWriter<RecordUndo<DeletedTask>>,
    mut archive: MessageWriter<ArchiveItem<DeletedTask>>,
) {
    let Ok(mut board) = boards.get_mut(trigger.event_target()) else {
        return;
    };
    let id = &trigger.event().payload.task_id;
    let Some(removed) = board.tasks.iter().find(|task| &task.id == id).cloned() else {
        return;
    };
    match TaskDeleted::try_from((board.root.as_path(), id.as_str())) {
        Ok(_) => {
            board.tasks.retain(|task| &task.id != id);
            if board.selected_id.as_deref() == Some(id.as_str()) {
                board.selected_id = board.tasks.first().map(|task| task.id.clone());
            }
            let size_bytes = removed.title.len() + removed.description.len();
            let payload = DeletedTask {
                root: board.root.clone(),
                task: removed.clone(),
            };
            undo.write(RecordUndo {
                label: removed.title.clone(),
                payload: payload.clone(),
            });
            archive.write(ArchiveItem {
                label: removed.title,
                payload,
                size_bytes,
            });
            board.error = None;
        }
        Err(error) => {
            board.error = Some(error);
        }
    }
    board.dirty = true;
}

fn on_launch_session(
    trigger: On<UiEvent<TasksLaunchSessionRequest>>,
    mut boards: Query<&mut TasksBoard>,
    time: Option<Res<Time>>,
    mut commands: Commands,
) {
    let entity: Entity = trigger.event_target();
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
    let _ = TaskWritten::try_from((board.root.as_path(), &task));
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
    commands.trigger(UiEvent {
        page: entity,
        payload: PromptRequest {
            text: prompt,
            target_url: None,
            attachments: Vec::new(),
        },
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use vmux_test::{TestCorePlugins, TestTempDir};

    use super::super::view_prefs::PageViewPrefs;
    use super::*;
    use crate::TaskPriority;

    fn board_app(root: &Path) -> (App, Entity) {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            TestCorePlugins,
            BoardPlugin,
        ));
        let entity = app
            .world_mut()
            .spawn(TasksBoard {
                root: root.to_path_buf(),
                ..Default::default()
            })
            .id();
        (app, entity)
    }

    #[test]
    fn creates_updates_launches_and_deletes_tasks_in_markdown_store() {
        let dir = TestTempDir::new("vmux-tasks-board").unwrap();
        let (mut app, entity) = board_app(dir.path());

        app.world_mut().trigger(UiEvent {
            page: entity,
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

        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: TasksLaunchSessionRequest {
                task_id: "TSK-1".into(),
            },
        });
        app.update();

        let board = app.world().get::<TasksBoard>(entity).unwrap();
        assert_eq!(board.tasks[0].status, TaskStatus::InProgress);
        assert_eq!(board.tasks[0].branch, "tsk-1");

        let reloaded = TaskList::from(dir.path()).0;
        assert_eq!(reloaded.len(), 1);
        assert_eq!(reloaded[0].status, TaskStatus::InProgress);
        assert_eq!(reloaded[0].branch, "tsk-1");

        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: TasksDeleteRequest {
                task_id: "TSK-1".into(),
            },
        });
        app.update();
        assert!(TaskList::from(dir.path()).0.is_empty());
    }

    #[test]
    fn rejects_traversal_task_ids_on_write_delete_and_parse() {
        let dir = TestTempDir::new("vmux-tasks-traversal").unwrap();
        let outside = dir.write_file("outside.md", "keep").unwrap();
        assert!(TaskDeleted::try_from((dir.path(), "../../outside")).is_err());
        assert!(outside.exists());
        assert!(
            TaskWritten::try_from((
                dir.path(),
                &TaskItem {
                    id: "../escape".into(),
                    title: "bad".into(),
                    ..Default::default()
                }
            ))
            .is_err()
        );
        let parsed = TaskItem::try_from(("TSK-7", "---\nid: ../escape\ntitle: ok\n---\nbody"))
            .expect("falls back to safe id");
        assert_eq!(parsed.id, "TSK-7");
        assert!(TaskItem::try_from(("../escape", "body")).is_err());
    }

    #[test]
    fn initial_selection_prefers_active_task_over_done() {
        let dir = TestTempDir::new("vmux-tasks-select").unwrap();
        TaskWritten::try_from((
            dir.path(),
            &TaskItem {
                id: "VMX-398".into(),
                title: "Completed task".into(),
                status: TaskStatus::Done,
                ..Default::default()
            },
        ))
        .unwrap();
        TaskWritten::try_from((
            dir.path(),
            &TaskItem {
                id: "VMX-401".into(),
                title: "Active task".into(),
                status: TaskStatus::InProgress,
                ..Default::default()
            },
        ))
        .unwrap();
        let (mut app, entity) = board_app(dir.path());
        app.update();
        let board = app.world().get::<TasksBoard>(entity).unwrap();
        assert_eq!(board.selected_id.as_deref(), Some("VMX-401"));
    }

    #[test]
    fn select_and_filter_sync_multi_selection_and_view_prefs() {
        let dir = TestTempDir::new("vmux-tasks-prefs").unwrap();
        let (mut app, entity) = board_app(dir.path());

        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: TasksSelectRequest {
                task_id: Some("TSK-42".into()),
            },
        });
        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: TasksFilterCycleRequest {
                cycle: Some("Sprint 9".into()),
            },
        });
        app.update();

        let selection = app.world().get::<Selection<String>>(entity).unwrap();
        assert!(selection.selected.contains("TSK-42"));
        assert_eq!(selection.focus.as_deref(), Some("TSK-42"));

        let prefs = app
            .world()
            .iter_entities()
            .find_map(|entity| entity.get::<vmux_store::RonDocument<PageViewPrefs>>())
            .unwrap();
        assert_eq!(
            prefs
                .0
                .views
                .get("tasks")
                .and_then(|view| view.active_filter.as_deref()),
            Some("Sprint 9")
        );
    }
}
