use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_contract::event::{ExplorerDocument, ExplorerFileDeleted, ExplorerNavigateRequest};
use vmux_ecs::{Dirty, OperationBundle, OperationCompleted, OperationState, OperationTarget};

use super::{
    CreateEntry, DeleteEntry, ExplorerCreateOutcome, ExplorerCreateTask, ExplorerDeleteOutcome,
    ExplorerDeleteTask,
};
use crate::host::explorer::fs::ExplorerFs;
use crate::host::explorer::{
    ExplorerTree, ExplorerTreeDirRefresh, ExplorerTreeSubtreeEvict, UsesExplorerTree,
};
use crate::host::feedback::ExplorerFeedback;

pub(super) struct OperationsPlugin;

impl Plugin for OperationsPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, (drain_creates, drain_deletes))
            .add_observer(create)
            .add_observer(delete);
    }
}

fn create(
    trigger: On<CreateEntry>,
    views: Query<&UsesExplorerTree>,
    trees: Query<&ExplorerTree>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(tree_of) = views.get(entity) else {
        return;
    };
    let Ok(tree) = trees.get(tree_of.0) else {
        return;
    };
    let root = tree.root.clone();
    let parent = trigger.event().parent.clone();
    let name = trigger.event().name.clone();
    let is_dir = trigger.event().is_dir;
    let waker = wake
        .as_deref()
        .map(|wake: &vmux_ecs::JobWake| wake.0.clone());
    let task = IoTaskPool::get().spawn(async move {
        let outcome = ExplorerFs::new(&root)
            .and_then(|fs| fs.create(&parent, &name, is_dir))
            .map(|path| ExplorerCreateOutcome {
                path,
                parent,
                is_dir,
            });
        if let Some(waker) = waker {
            waker.wake();
        }
        outcome
    });
    commands.spawn((
        OperationBundle::try_new("file.create").unwrap().running(),
        OperationTarget::new(entity),
        ChildOf(entity),
        ExplorerCreateTask(task),
    ));
}

fn delete(
    trigger: On<DeleteEntry>,
    views: Query<&UsesExplorerTree>,
    trees: Query<&ExplorerTree>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let entity = trigger.event_target();
    let Ok(tree_of) = views.get(entity) else {
        return;
    };
    let Ok(tree) = trees.get(tree_of.0) else {
        return;
    };
    let root = tree.root.clone();
    let path = trigger.event().path.clone();
    let waker = wake
        .as_deref()
        .map(|wake: &vmux_ecs::JobWake| wake.0.clone());
    let task = IoTaskPool::get().spawn(async move {
        let outcome =
            ExplorerFs::new(&root)
                .and_then(|fs| fs.delete(&path))
                .map(|(parent, was_dir)| ExplorerDeleteOutcome {
                    path,
                    parent,
                    was_dir,
                });
        if let Some(waker) = waker {
            waker.wake();
        }
        outcome
    });
    commands.spawn((
        OperationBundle::try_new("file.delete").unwrap().running(),
        OperationTarget::new(entity),
        ChildOf(entity),
        ExplorerDeleteTask(task),
    ));
}

fn drain_creates(
    mut tasks: Query<(
        Entity,
        &mut ExplorerCreateTask,
        &OperationTarget,
        &OperationState,
    )>,
    views: Query<&UsesExplorerTree>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let poll = vmux_ecs::TaskPoll(wake.as_deref());
    for (task_entity, mut pending, target, state) in &mut tasks {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(task_entity).remove::<ExplorerCreateTask>();
            continue;
        }
        let Some(result) = poll.poll(&mut pending.0) else {
            continue;
        };
        let webview = target.entity();
        commands.trigger(OperationCompleted::from_result(task_entity, &result));
        commands.entity(task_entity).remove::<ExplorerCreateTask>();
        let Ok(tree_of) = views.get(webview) else {
            continue;
        };
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(error) => {
                commands.trigger(ExplorerFeedback {
                    target: webview,
                    ok: false,
                    message: error,
                });
                continue;
            }
        };
        commands.trigger(ExplorerTreeDirRefresh {
            tree: tree_of.0,
            path: outcome.parent,
        });
        commands
            .entity(webview)
            .insert(Dirty::<ExplorerTree>::new());
        let kind = if outcome.is_dir { "folder" } else { "file" };
        if !outcome.is_dir {
            commands.trigger(ExplorerNavigateRequest {
                entity: webview,
                path: outcome.path.clone(),
                top_line: 0,
                selection: None,
            });
        }
        commands.trigger(ExplorerFeedback {
            target: webview,
            ok: true,
            message: format!(
                "Created {kind} {}",
                outcome
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
        });
    }
}

fn drain_deletes(
    mut tasks: Query<(
        Entity,
        &mut ExplorerDeleteTask,
        &OperationTarget,
        &OperationState,
    )>,
    views: Query<(&ExplorerDocument, &UsesExplorerTree)>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let poll = vmux_ecs::TaskPoll(wake.as_deref());
    for (task_entity, mut pending, target, state) in &mut tasks {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(task_entity).remove::<ExplorerDeleteTask>();
            continue;
        }
        let Some(result) = poll.poll(&mut pending.0) else {
            continue;
        };
        let webview = target.entity();
        commands.trigger(OperationCompleted::from_result(task_entity, &result));
        commands.entity(task_entity).remove::<ExplorerDeleteTask>();
        let Ok((file_view, tree_of)) = views.get(webview) else {
            continue;
        };
        let outcome = match result {
            Ok(outcome) => outcome,
            Err(error) => {
                commands.trigger(ExplorerFeedback {
                    target: webview,
                    ok: false,
                    message: error,
                });
                continue;
            }
        };
        let open_path = if file_view.path.starts_with(&outcome.path) {
            Some(outcome.parent.clone())
        } else {
            None
        };
        if outcome.was_dir {
            commands.trigger(ExplorerTreeSubtreeEvict {
                tree: tree_of.0,
                path: outcome.path.clone(),
            });
        }
        commands.trigger(ExplorerTreeDirRefresh {
            tree: tree_of.0,
            path: outcome.parent,
        });
        commands
            .entity(webview)
            .insert(Dirty::<ExplorerTree>::new());
        commands.trigger(ExplorerFileDeleted {
            entity: webview,
            path: outcome.path.clone(),
        });
        if let Some(path) = open_path {
            commands.trigger(ExplorerNavigateRequest {
                entity: webview,
                path,
                top_line: 0,
                selection: None,
            });
        }
        commands.trigger(ExplorerFeedback {
            target: webview,
            ok: true,
            message: format!(
                "Deleted {}",
                outcome
                    .path
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
            ),
        });
    }
}
