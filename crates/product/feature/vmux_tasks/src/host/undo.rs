use std::path::PathBuf;

use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, MessageReader, Query, on_message};
use serde::{Deserialize, Serialize};
use vmux_ecs::{
    ArchivePlugin, ArchiveRestored, ArchiveSet, RedoApplied, UndoApplied, UndoPlugin, UndoSet,
};

use crate::TaskItem;
use crate::platform::{Host, TasksPlatform};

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
            ArchivePlugin::<DeletedTask>::default(),
        ))
        .add_systems(
            Update,
            (
                restore.run_if(on_message::<UndoApplied<DeletedTask>>),
                reapply.run_if(on_message::<RedoApplied<DeletedTask>>),
            )
                .chain()
                .after(undo_set),
        )
        .add_systems(
            Update,
            restore_archived
                .run_if(on_message::<ArchiveRestored<DeletedTask>>)
                .after(archive_set),
        );
    }
}

fn restore(
    mut applied: MessageReader<UndoApplied<DeletedTask>>,
    mut boards: Query<&mut TasksBoard>,
) {
    for event in applied.read() {
        let deleted = &event.entry.payload;
        let write_result = Host::write(&deleted.root, &deleted.task);
        for mut board in boards.iter_mut() {
            if board.root != deleted.root {
                continue;
            }
            match &write_result {
                Ok(()) => {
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
    mut applied: MessageReader<RedoApplied<DeletedTask>>,
    mut boards: Query<&mut TasksBoard>,
) {
    for event in applied.read() {
        let deleted = &event.entry.payload;
        let delete_result = Host::delete(&deleted.root, &deleted.task.id);
        for mut board in boards.iter_mut() {
            if board.root != deleted.root {
                continue;
            }
            match &delete_result {
                Ok(()) => {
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
    mut restored: MessageReader<ArchiveRestored<DeletedTask>>,
    mut boards: Query<&mut TasksBoard>,
) {
    for event in restored.read() {
        let deleted = &event.entry.payload;
        let write_result = Host::write(&deleted.root, &deleted.task);
        for mut board in boards.iter_mut() {
            if board.root != deleted.root {
                continue;
            }
            match &write_result {
                Ok(()) => {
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
    use vmux_ecs::{
        ArchivedItems, RedoRequest, RestoreLatestArchived, UiEvent, UndoRequest, UndoToast,
    };
    use vmux_test::{TestCorePlugins, TestTempDir};

    use super::*;
    use crate::host::board::BoardPlugin;
    use crate::{TaskPriority, TasksCreateRequest, TasksDeleteRequest};

    fn board_app(root: &std::path::Path) -> (App, bevy_ecs::prelude::Entity) {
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
        assert!(Host::list(dir.path()).is_empty());
        assert_eq!(
            app.world()
                .resource::<UndoToast<DeletedTask>>()
                .entry
                .as_ref()
                .map(|entry| entry.label.as_str()),
            Some("Wire undo stack")
        );
        assert_eq!(
            app.world()
                .resource::<ArchivedItems<DeletedTask>>()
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
        assert_eq!(Host::list(dir.path()).len(), 1);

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
        assert!(Host::list(dir.path()).is_empty());

        app.world_mut()
            .write_message(RestoreLatestArchived::<DeletedTask>::default());
        app.update();
        let board = app.world().get::<TasksBoard>(entity).unwrap();
        assert_eq!(board.tasks.len(), 1);
        assert_eq!(board.tasks[0].id, "TSK-1");
        assert_eq!(Host::list(dir.path()).len(), 1);
    }
}
