use std::path::PathBuf;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, PopulatedMessageReader, Query};
use serde::{Deserialize, Serialize};
use vmux_ecs::{
    ArchivePlugin, ArchiveRestored, ArchiveSet, RedoApplied, UndoApplied, UndoPlugin, UndoSet,
    UndoToastBridgePlugin,
};

use crate::TaskItem;
#[cfg(test)]
use crate::platform::TaskList;
use crate::platform::{TaskDeleted, TaskWritten};

use super::board::TasksBoard;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeletedTask {
    pub root: PathBuf,
    pub task: TaskItem,
}

pub(super) struct TasksUndoPlugin;

impl Plugin for TasksUndoPlugin {
    fn build(&self, app: &mut App) {
        let undo_set = UndoSet::of::<DeletedTask>();
        let archive_set = ArchiveSet::of::<DeletedTask>();
        app.add_plugins((
            UndoPlugin::<DeletedTask>::default(),
            UndoToastBridgePlugin::<DeletedTask>::default(),
            ArchivePlugin::<DeletedTask>::default(),
        ))
        .add_systems(Update, (restore, reapply).chain().after(undo_set))
        .add_systems(Update, restore_archived.after(archive_set));
    }
}

fn restore(
    mut applied: PopulatedMessageReader<UndoApplied<DeletedTask>>,
    mut boards: Query<&mut TasksBoard>,
) {
    for event in applied.read() {
        let deleted = &event.entry.payload;
        let write_result = TaskWritten::try_from((deleted.root.as_path(), &deleted.task));
        for mut board in boards.iter_mut() {
            if board.root != deleted.root {
                continue;
            }
            match &write_result {
                Ok(_) => {
                    if !board.tasks.iter().any(|task| task.id == deleted.task.id) {
                        board.tasks.push(deleted.task.clone());
                    }
                    board.selected_id = Some(deleted.task.id.clone());
                    board.error = None;
                }
                Err(error) => {
                    board.error = Some(error.clone());
                }
            }
            board.dirty = true;
        }
    }
}

fn reapply(
    mut applied: PopulatedMessageReader<RedoApplied<DeletedTask>>,
    mut boards: Query<&mut TasksBoard>,
) {
    for event in applied.read() {
        let deleted = &event.entry.payload;
        let delete_result =
            TaskDeleted::try_from((deleted.root.as_path(), deleted.task.id.as_str()));
        for mut board in boards.iter_mut() {
            if board.root != deleted.root {
                continue;
            }
            match &delete_result {
                Ok(_) => {
                    board.tasks.retain(|task| task.id != deleted.task.id);
                    if board.selected_id.as_deref() == Some(deleted.task.id.as_str()) {
                        board.selected_id = board.tasks.first().map(|task| task.id.clone());
                    }
                    board.error = None;
                }
                Err(error) => {
                    board.error = Some(error.clone());
                }
            }
            board.dirty = true;
        }
    }
}

fn restore_archived(
    mut restored: PopulatedMessageReader<ArchiveRestored<DeletedTask>>,
    mut boards: Query<&mut TasksBoard>,
) {
    for event in restored.read() {
        let deleted = &event.entry.payload;
        let write_result = TaskWritten::try_from((deleted.root.as_path(), &deleted.task));
        for mut board in boards.iter_mut() {
            if board.root != deleted.root {
                continue;
            }
            match &write_result {
                Ok(_) => {
                    if !board.tasks.iter().any(|task| task.id == deleted.task.id) {
                        board.tasks.push(deleted.task.clone());
                    }
                    board.selected_id = Some(deleted.task.id.clone());
                    board.error = None;
                }
                Err(error) => {
                    board.error = Some(error.clone());
                }
            }
            board.dirty = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use bevy_ecs::prelude::Entity;
    use vmux_ecs::{
        ArchivedItems, RedoRequest, RestoreLatestArchived, ToastQueue, TriggerToastAction, UiEvent,
        UndoRequest, UndoToast,
    };
    use vmux_test::{TestCorePlugins, TestTempDir};

    use super::*;
    use crate::host::board::BoardPlugin;
    use crate::{TaskPriority, TasksCreateRequest, TasksDeleteRequest};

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
    fn delete_task_records_undo_and_archive_and_restores_cleanly() {
        let dir = TestTempDir::new("vmux-tasks-undo").unwrap();
        let (mut app, entity) = board_app(dir.path());

        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: TasksCreateRequest {
                title: "Wire undo stack".into(),
                priority: TaskPriority::High,
                cycle: "Sprint 4".into(),
                description: "Restore deleted tasks".into(),
            },
        });
        app.update();

        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: TasksDeleteRequest {
                task_id: "TSK-1".into(),
            },
        });
        app.update();

        assert!(
            app.world()
                .get::<TasksBoard>(entity)
                .unwrap()
                .tasks
                .is_empty()
        );
        assert!(TaskList::from(dir.path()).0.is_empty());
        assert_eq!(
            app.world_mut()
                .query::<&UndoToast<DeletedTask>>()
                .single(app.world())
                .unwrap()
                .entry
                .as_ref()
                .map(|entry| entry.label.as_str()),
            Some("Wire undo stack")
        );
        assert_eq!(
            app.world_mut()
                .query::<&ArchivedItems<DeletedTask>>()
                .single(app.world())
                .unwrap()
                .entries
                .len(),
            1
        );

        app.world_mut()
            .write_message(UndoRequest::<DeletedTask>::default());
        app.update();

        let board = app.world().get::<TasksBoard>(entity).unwrap();
        assert_eq!(board.tasks.len(), 1);
        assert_eq!(board.tasks[0].id, "TSK-1");
        assert_eq!(board.tasks[0].title, "Wire undo stack");
        assert_eq!(TaskList::from(dir.path()).0.len(), 1);

        app.world_mut()
            .write_message(RedoRequest::<DeletedTask>::default());
        app.update();
        assert!(
            app.world()
                .get::<TasksBoard>(entity)
                .unwrap()
                .tasks
                .is_empty()
        );
        assert!(TaskList::from(dir.path()).0.is_empty());

        app.world_mut()
            .write_message(RestoreLatestArchived::<DeletedTask>::default());
        app.update();
        let board = app.world().get::<TasksBoard>(entity).unwrap();
        assert_eq!(board.tasks.len(), 1);
        assert_eq!(board.tasks[0].id, "TSK-1");
        assert_eq!(TaskList::from(dir.path()).0.len(), 1);
    }

    #[test]
    fn delete_task_pushes_global_undo_toast_and_action_restores_task() {
        let dir = TestTempDir::new("vmux-tasks-undo-toast").unwrap();
        let (mut app, entity) = board_app(dir.path());

        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: TasksCreateRequest {
                title: "Toast undo task".into(),
                priority: TaskPriority::Medium,
                cycle: "Sprint 5".into(),
                description: "Bridge undo toast".into(),
            },
        });
        app.update();

        app.world_mut().trigger(UiEvent {
            page: entity,
            payload: TasksDeleteRequest {
                task_id: "TSK-1".into(),
            },
        });
        app.update();

        let queue = app
            .world_mut()
            .query::<&ToastQueue>()
            .single(app.world())
            .unwrap()
            .clone();
        assert_eq!(queue.entries.len(), 1);
        assert_eq!(queue.entries[0].title, "Toast undo task");
        assert_eq!(queue.entries[0].action_label.as_deref(), Some("Undo"));
        let toast_id = queue.entries[0].id;

        app.world_mut()
            .write_message(TriggerToastAction { id: toast_id });
        app.update();
        app.update();

        assert!(
            app.world_mut()
                .query::<&ToastQueue>()
                .single(app.world())
                .unwrap()
                .entries
                .is_empty()
        );
        let board = app.world().get::<TasksBoard>(entity).unwrap();
        assert_eq!(board.tasks.len(), 1);
        assert_eq!(board.tasks[0].id, "TSK-1");
        assert_eq!(TaskList::from(dir.path()).0.len(), 1);
    }
}
