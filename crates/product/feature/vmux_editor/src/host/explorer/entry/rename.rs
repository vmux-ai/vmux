use crate::host::explorer::UsesExplorerTree;
use std::future::Future;
use std::path::Path;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};
use vmux_knowledge::RawSnapshot;

use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use vmux_ecs::{
    JobWake, Operation, OperationCompleted, OperationRetained, OperationState, OperationTarget,
    Order,
};
use vmux_knowledge::{
    ApplyKnowledgeRename, KnowledgeIndex, KnowledgeReady, KnowledgeRenameComplete,
    KnowledgeRenamePrepared, MaterializeKnowledge, PrepareKnowledgeRename, RetireKnowledge,
};

use super::{
    BeginRename, CapturePending, ExplorerRenameOutcome, ExplorerRenameTask, KnowledgeSourceTask,
    RenameEntry, RenameFinished, RenamePending, RenameRootFacts, RenameRootTask, RenameSequence,
    VaultRenameActive, VaultRenameRoot,
};
use crate::host::editor::{FileNavigateRequest, FileView};
use crate::host::explorer::fs::ExplorerFs;
use crate::host::explorer::{
    ExplorerState, ExplorerTree, ExplorerTreeDirRefresh, ExplorerTreeDirty,
    ExplorerTreeSubtreeEvict, OpenEditorsDirty,
};
use crate::host::feedback::ExplorerFeedback;

pub(super) struct RenamePlugin;

impl Plugin for RenamePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                drain_roots,
                select_roots,
                start_snapshots,
                drain_sources,
                drain_completed,
            ),
        )
        .add_observer(rename)
        .add_observer(prepare)
        .add_observer(begin_prepared)
        .add_observer(begin)
        .add_observer(complete_rewrites)
        .add_observer(finish);
    }
}

fn rename(
    trigger: On<RenameEntry>,
    views: Query<&UsesExplorerTree>,
    trees: Query<&ExplorerTree>,
    wake: Option<Res<JobWake>>,
    mut sequence: ResMut<RenameSequence>,
    mut commands: Commands,
) {
    let view = trigger.event_target();
    let Ok(tree_of) = views.get(view) else { return };
    let Ok(tree) = trees.get(tree_of.0) else {
        return;
    };
    let root = tree.root.clone();
    let old = trigger.event().path.clone();
    sequence.0 = sequence.0.wrapping_add(1);
    let entity = commands
        .spawn((
            Operation::bundle("file.rename").unwrap().running(),
            OperationTarget::new(view),
            OperationRetained,
            Order(sequence.0),
        ))
        .id();
    let Some(parent) = old.parent().map(Path::to_path_buf) else {
        commands.trigger(RenameFinished {
            entity,
            moved: None,
            result: Err("Explorer root cannot be changed".to_string()),
        });
        return;
    };
    let vault = vmux_knowledge::KnowledgeVault::user().root;
    commands.entity(entity).insert(RenamePending {
        root: root.clone(),
        old,
        parent,
        name: trigger.event().name.clone(),
    });
    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
    let task = IoTaskPool::get().spawn(async move {
        let facts = RenameRootFacts {
            project: root.canonicalize().ok(),
            vault: vault.canonicalize().ok(),
        };
        if let Some(wake) = wake {
            vmux_ecs::JobWakeOps(&wake).wake();
        }
        facts
    });
    commands.entity(entity).insert(RenameRootTask(task));
}

fn drain_roots(
    mut tasks: Query<(Entity, &mut RenameRootTask, &OperationState)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, mut task, state) in &mut tasks {
        let Poll::Ready(facts) = Future::poll(Pin::new(&mut task.0), &mut context) else {
            continue;
        };
        commands.entity(entity).remove::<RenameRootTask>();
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands
                .entity(entity)
                .remove::<(RenamePending, OperationRetained)>();
            continue;
        }
        commands.entity(entity).insert(facts);
    }
}

fn select_roots(facts: Query<(Entity, &RenameRootFacts, &OperationState)>, mut commands: Commands) {
    for (entity, facts, state) in &facts {
        commands.entity(entity).remove::<RenameRootFacts>();
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands
                .entity(entity)
                .remove::<(RenamePending, OperationRetained)>();
            continue;
        }
        if let Some(root) = facts.project.as_ref()
            && facts.vault.as_ref() == Some(root)
        {
            commands
                .entity(entity)
                .insert((VaultRenameRoot(root.clone()), CapturePending));
        } else {
            commands.trigger(BeginRename { entity });
        }
    }
}

type WaitingCaptures<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static VaultRenameRoot,
        &'static Order,
        &'static OperationState,
    ),
    With<CapturePending>,
>;

fn start_snapshots(
    pending: WaitingCaptures,
    active: Query<&VaultRenameRoot, With<VaultRenameActive>>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let mut held = std::collections::HashSet::new();
    for root in &active {
        held.insert(root.0.clone());
    }
    let mut waiting = pending.iter().collect::<Vec<_>>();
    waiting.sort_by_key(|(_, _, order, _)| order.0);
    for (entity, root, _, state) in waiting {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).remove::<(
                RenamePending,
                CapturePending,
                VaultRenameRoot,
                OperationRetained,
            )>();
            continue;
        }
        if !held.insert(root.0.clone()) {
            continue;
        }
        let root = root.0.clone();
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        let task = IoTaskPool::get().spawn(async move {
            let result = RawSnapshot::capture(&root).map_err(|error| error.to_string());
            if let Some(wake) = wake {
                vmux_ecs::JobWakeOps(&wake).wake();
            }
            result
        });
        commands
            .entity(entity)
            .remove::<CapturePending>()
            .insert((VaultRenameActive, KnowledgeSourceTask(task)));
    }
}

fn drain_sources(
    mut sources: Query<(Entity, &mut KnowledgeSourceTask, &OperationState)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, mut source, state) in &mut sources {
        let Poll::Ready(result) = Future::poll(Pin::new(&mut source.0), &mut context) else {
            continue;
        };
        commands.entity(entity).remove::<KnowledgeSourceTask>();
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).remove::<(
                RenamePending,
                VaultRenameRoot,
                VaultRenameActive,
                OperationRetained,
            )>();
            continue;
        }
        match result {
            Ok(snapshot) => {
                commands.entity(entity).insert(KnowledgeIndex::default());
                commands.trigger(MaterializeKnowledge { entity, snapshot });
            }
            Err(error) => {
                commands.trigger(RenameFinished {
                    entity,
                    moved: None,
                    result: Err(error),
                });
            }
        }
    }
}

type ReadyRenames<'w, 's> = Query<
    'w,
    's,
    (&'static RenamePending, &'static OperationState),
    (Without<ExplorerRenameTask>, Without<ExplorerRenameOutcome>),
>;

fn prepare(trigger: On<KnowledgeReady>, pending: ReadyRenames, mut commands: Commands) {
    let Ok((pending, state)) = pending.get(trigger.entity) else {
        return;
    };
    if !matches!(state, OperationState::Pending | OperationState::Running) {
        commands.trigger(RetireKnowledge {
            entity: trigger.entity,
        });
        commands.entity(trigger.entity).remove::<(
            RenamePending,
            VaultRenameRoot,
            VaultRenameActive,
            OperationRetained,
        )>();
        return;
    }
    commands.trigger(PrepareKnowledgeRename {
        entity: trigger.entity,
        old: pending.old.clone(),
        new: pending.old.with_file_name(&pending.name),
    });
}

fn begin_prepared(trigger: On<KnowledgeRenamePrepared>, mut commands: Commands) {
    commands.trigger(BeginRename {
        entity: trigger.entity,
    });
}

fn begin(
    trigger: On<BeginRename>,
    pending: ReadyRenames,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let Ok((pending, state)) = pending.get(trigger.entity) else {
        return;
    };
    if !matches!(state, OperationState::Pending | OperationState::Running) {
        commands.trigger(RetireKnowledge {
            entity: trigger.entity,
        });
        commands.entity(trigger.entity).remove::<(
            RenamePending,
            VaultRenameRoot,
            VaultRenameActive,
            OperationRetained,
        )>();
        return;
    }
    let root = pending.root.clone();
    let old_path = pending.old.clone();
    let parent = pending.parent.clone();
    let name = pending.name.clone();
    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
    let task = IoTaskPool::get().spawn(async move {
        let result =
            ExplorerFs::new(&root).and_then(|filesystem| filesystem.rename(&old_path, &name));
        if let Some(wake) = wake {
            vmux_ecs::JobWakeOps(&wake).wake();
        }
        let (new_path, was_dir) = result?;
        Ok(ExplorerRenameOutcome {
            old_path,
            new_path,
            parent,
            was_dir,
        })
    });
    commands
        .entity(trigger.entity)
        .insert(ExplorerRenameTask(task));
}

fn complete_rewrites(
    trigger: On<KnowledgeRenameComplete>,
    outcomes: Query<&ExplorerRenameOutcome>,
    mut commands: Commands,
) {
    let Ok(outcome) = outcomes.get(trigger.entity) else {
        return;
    };
    commands.trigger(RenameFinished {
        entity: trigger.entity,
        moved: Some(outcome.clone()),
        result: trigger.result.clone(),
    });
}

fn drain_completed(
    mut tasks: Query<(
        Entity,
        &mut ExplorerRenameTask,
        &OperationState,
        Option<&KnowledgeIndex>,
    )>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, mut task, state, knowledge) in &mut tasks {
        let Poll::Ready(result) = Future::poll(Pin::new(&mut task.0), &mut context) else {
            continue;
        };
        commands.entity(entity).remove::<ExplorerRenameTask>();
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            let moved = result.ok();
            commands.trigger(RenameFinished {
                entity,
                moved,
                result: Err("Rename canceled".to_string()),
            });
            continue;
        }
        match result {
            Ok(outcome) if knowledge.is_some() => {
                let old = outcome.old_path.clone();
                let new = outcome.new_path.clone();
                commands.entity(entity).insert(outcome);
                commands.trigger(ApplyKnowledgeRename { entity, old, new });
            }
            Ok(outcome) => {
                commands.trigger(RenameFinished {
                    entity,
                    moved: Some(outcome),
                    result: Ok(()),
                });
            }
            Err(error) => {
                commands.trigger(RenameFinished {
                    entity,
                    moved: None,
                    result: Err(error),
                });
            }
        }
    }
}

fn finish(
    trigger: On<RenameFinished>,
    operations: Query<Option<&OperationTarget>, With<Operation>>,
    mut views: Query<(&FileView, &mut ExplorerState, &UsesExplorerTree)>,
    mut commands: Commands,
) {
    let entity = trigger.entity;
    commands.trigger(RetireKnowledge { entity });
    commands.entity(entity).remove::<(
        RenamePending,
        ExplorerRenameOutcome,
        VaultRenameRoot,
        VaultRenameActive,
        OperationRetained,
    )>();
    let Ok(target) = operations.get(entity) else {
        return;
    };
    commands.trigger(OperationCompleted::from_result(entity, &trigger.result));
    let Some(target) = target else { return };
    let webview = target.entity();
    let Ok((file_view, mut state, tree_of)) = views.get_mut(webview) else {
        return;
    };
    let Some(outcome) = trigger.moved.clone() else {
        if let Err(error) = &trigger.result {
            commands.trigger(ExplorerFeedback::new(webview, false, error.clone()));
        }
        return;
    };
    for open in &mut state.open_editors {
        if let Ok(suffix) = open.strip_prefix(&outcome.old_path) {
            *open = outcome.new_path.join(suffix);
        }
    }
    let open_path = match file_view.path.strip_prefix(&outcome.old_path) {
        Ok(suffix) => Some(outcome.new_path.join(suffix)),
        Err(_) => None,
    };
    if outcome.was_dir {
        commands.trigger(ExplorerTreeSubtreeEvict {
            tree: tree_of.0,
            path: outcome.old_path.clone(),
        });
    }
    commands.trigger(ExplorerTreeDirRefresh {
        tree: tree_of.0,
        path: outcome.parent,
    });
    commands
        .entity(webview)
        .insert((ExplorerTreeDirty, OpenEditorsDirty));
    commands.queue(crate::host::parked_edits::RelocateBuffers {
        owner: webview,
        old_path: outcome.old_path.clone(),
        new_path: outcome.new_path.clone(),
    });
    if let Some(path) = open_path {
        commands.trigger(FileNavigateRequest::new(webview, path, 0));
    }
    let message = match &trigger.result {
        Ok(()) => format!(
            "Renamed to {}",
            outcome
                .new_path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
        ),
        Err(error) => error.clone(),
    };
    commands.trigger(ExplorerFeedback::new(
        webview,
        trigger.result.is_ok(),
        message,
    ));
}
