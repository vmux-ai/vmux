use std::path::PathBuf;
use std::sync::mpsc;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::store::{WorkspaceSaveRequest, WorkspaceStore};
use vmux_ecs::{EntityTarget, OperationBundle, Uuid};
use vmux_profile::SessionEnvironment;
use vmux_store::{AutoSave, AutoSaveSet, Phase, State, StorePath, StoreWriteResult};
use vmux_transport::ShutdownSet;

use super::commit::WorkspaceCommitPlugin;
use super::hydration::RestoreFailure;
use super::recovery::WorkspaceLoadRefused;
use super::snapshot::{CaptureSnapshot, PendingWrite, SnapshotSave, WorkspaceSavePlan};
use super::{DrainOrphansSet, DrainWritesSet};

pub(super) struct WorkspacePersistencePlugin;

impl Plugin for WorkspacePersistencePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(WorkspaceCommitPlugin)
            .add_message::<AppExit>()
            .add_observer(begin_auto)
            .add_observer(begin_direct)
            .add_observer(captured)
            .add_observer(write_completed)
            .add_observer(direct_completed)
            .add_observer(orphaned)
            .add_systems(Update, drain_writes.in_set(DrainWritesSet))
            .add_systems(
                Update,
                drain_orphans.in_set(DrainOrphansSet).after(DrainWritesSet),
            )
            .add_systems(
                Last,
                flush_attached.after(AutoSaveSet::Flush).before(ShutdownSet),
            )
            .add_systems(
                Last,
                flush_orphans.after(AutoSaveSet::Flush).before(ShutdownSet),
            );
    }
}

#[derive(Event)]
pub(super) struct AutoSnapshot {
    pub(super) target: EntityTarget<AutoSave<WorkspaceStore>>,
    pub(super) path: PathBuf,
    pub(super) save: Option<WorkspaceSavePlan>,
    pub(super) commit: bool,
}

#[derive(Event)]
pub(super) struct ImmediateSave {
    pub(super) request: WorkspaceSaveRequest,
    pub(super) save: Option<WorkspaceSavePlan>,
}

#[derive(Event)]
pub(super) struct Captured {
    pub(super) target: EntityTarget<AutoSave<WorkspaceStore>>,
    pub(super) pending: Option<PendingWrite>,
}

#[derive(Event)]
pub(super) struct WriteCompleted {
    pub(super) capture: Uuid,
    pub(super) target: EntityTarget<AutoSave<WorkspaceStore>>,
    pub(super) revision: u64,
    pub(super) path: PathBuf,
    pub(super) result: Result<(), String>,
}

#[derive(Event)]
pub(super) struct DirectCompleted {
    pub(super) result: Result<(), String>,
}

#[derive(Event)]
pub(super) struct Orphaned {
    pub(super) target: EntityTarget<AutoSave<WorkspaceStore>>,
    pub(super) pending: Option<PendingWrite>,
}

#[derive(Component)]
pub(super) struct OrphanWrite;

#[derive(Event)]
pub(super) struct Written;

fn begin_auto(
    mut request: On<AutoSnapshot>,
    refused: Option<Res<WorkspaceLoadRefused>>,
    failures: Query<(&StorePath, &RestoreFailure)>,
    mut stores: Query<(
        &StorePath,
        &mut State,
        Has<PendingWrite>,
        Has<AutoSave<WorkspaceStore>>,
    )>,
    mut commands: Commands,
) {
    let request = request.event_mut();
    if request.save.is_none() || SessionEnvironment::from(()).test || refused.is_some() {
        return;
    }
    if stores
        .iter()
        .any(|(store, state, _, _)| store.0 == request.path && state.phase != Phase::Ready)
    {
        return;
    }
    for (store, failure) in &failures {
        if store.0 == request.path && failure.backup.is_none() {
            tracing::warn!(
                "Workspace save blocked until the failed restore can be backed up: {:?}",
                store.0
            );
            return;
        }
    }
    let Ok((_, mut state, pending, is_auto_save)) =
        stores.get_mut(vmux_ecs::EntityTargetOps(request.target).entity())
    else {
        return;
    };
    if !is_auto_save || pending {
        return;
    }
    if state.phase != Phase::Ready || state.saving.is_some() {
        return;
    }
    let Some(revision) = state.dirty.take() else {
        return;
    };
    state.saving = Some(revision);
    let Some(save) = request.save.take() else {
        return;
    };
    commands.queue(CaptureSnapshot {
        capture: Uuid(uuid::Uuid::new_v4().to_string()),
        target: request.target,
        revision,
        path: request.path.clone(),
        save,
        commit: request.commit,
    });
}

fn begin_direct(
    mut request: On<ImmediateSave>,
    refused: Option<Res<WorkspaceLoadRefused>>,
    stores: Query<(&StorePath, &State)>,
    failures: Query<(&StorePath, &RestoreFailure)>,
    mut pending: Query<(
        Entity,
        Option<&EntityTarget<AutoSave<WorkspaceStore>>>,
        Has<OrphanWrite>,
        &mut PendingWrite,
    )>,
    mut commands: Commands,
) {
    let request = request.event_mut();
    if request.save.is_none() || SessionEnvironment::from(()).test || refused.is_some() {
        return;
    }
    if stores
        .iter()
        .any(|(store, state)| store.0 == request.request.path && state.phase != Phase::Ready)
    {
        return;
    }
    for (store, failure) in &failures {
        if store.0 == request.request.path && failure.backup.is_none() {
            tracing::warn!(
                "Workspace save blocked until the failed restore can be backed up: {:?}",
                store.0
            );
            return;
        }
    }
    for (entity, target, orphan, mut write) in &mut pending {
        if write.path != request.request.path {
            continue;
        }
        let result = match write.result.take() {
            Some(mutex) => {
                let receiver = match mutex.into_inner() {
                    Ok(receiver) => receiver,
                    Err(poisoned) => poisoned.into_inner(),
                };
                match receiver.recv() {
                    Ok(result) => result,
                    Err(error) => Err(error.to_string()),
                }
            }
            None => Err("workspace writer result already consumed".to_string()),
        };
        commands.trigger(WriteCompleted {
            capture: write.capture.clone(),
            target: target.copied().unwrap_or_else(|| EntityTarget::new(entity)),
            revision: write.revision,
            path: write.path.clone(),
            result,
        });
        if orphan {
            commands.entity(entity).despawn();
        } else {
            commands.entity(entity).remove::<PendingWrite>();
        }
    }
    let Some(save) = request.save.take() else {
        return;
    };
    commands.queue(SnapshotSave {
        request: WorkspaceSaveRequest {
            path: request.request.path.clone(),
        },
        save,
    });
}

fn captured(
    mut request: On<Captured>,
    stores: Query<&State, With<AutoSave<WorkspaceStore>>>,
    mut commands: Commands,
) {
    let request = request.event_mut();
    let Some(pending) = request.pending.take() else {
        return;
    };
    if stores
        .get(vmux_ecs::EntityTargetOps(request.target).entity())
        .is_ok_and(|state| state.saving == Some(pending.revision))
    {
        commands
            .entity(vmux_ecs::EntityTargetOps(request.target).entity())
            .insert(pending);
    } else {
        commands.trigger(Orphaned {
            target: request.target,
            pending: Some(pending),
        });
    }
}

fn write_completed(
    request: On<WriteCompleted>,
    stores: Query<(&State, Option<&PendingWrite>), With<AutoSave<WorkspaceStore>>>,
    mut commands: Commands,
) {
    if let Err(error) = &request.result {
        tracing::warn!("Workspace save failed for {:?}: {error}", request.path);
    }
    let Ok((state, pending)) = stores.get(vmux_ecs::EntityTargetOps(request.target).entity())
    else {
        return;
    };
    if pending.is_some_and(|pending| pending.capture != request.capture || pending.result.is_some())
    {
        return;
    }
    let matches = state.saving == Some(request.revision);
    commands.trigger(StoreWriteResult::<WorkspaceStore>::new(
        vmux_ecs::EntityTargetOps(request.target).entity(),
        request.revision,
        request.result.clone(),
    ));
    if matches && request.result.is_ok() {
        commands.trigger(Written);
    }
}

fn direct_completed(request: On<DirectCompleted>, mut commands: Commands) {
    match &request.result {
        Ok(()) => {
            commands.trigger(Written);
        }
        Err(error) => tracing::warn!("{error}"),
    }
}

fn orphaned(mut request: On<Orphaned>, mut commands: Commands) {
    let request = request.event_mut();
    let Some(pending) = request.pending.take() else {
        return;
    };
    commands.spawn((
        OperationBundle::named("workspace.orphan-write").running(),
        OrphanWrite,
        request.target,
        pending,
    ));
}

fn drain_writes(
    mut writes: Populated<(Entity, &mut PendingWrite), With<AutoSave<WorkspaceStore>>>,
    mut commands: Commands,
) {
    for (entity, mut pending) in &mut writes {
        let Some(mutex) = pending.result.as_mut() else {
            continue;
        };
        let receiver = match mutex.get_mut() {
            Ok(receiver) => receiver,
            Err(poisoned) => poisoned.into_inner(),
        };
        let result = match receiver.try_recv() {
            Ok(result) => {
                pending.result = None;
                result
            }
            Err(mpsc::TryRecvError::Empty) => continue,
            Err(mpsc::TryRecvError::Disconnected) => {
                pending.result = None;
                Err("Workspace writer stopped before completion".to_string())
            }
        };
        commands.trigger(WriteCompleted {
            capture: pending.capture.clone(),
            target: EntityTarget::new(entity),
            revision: pending.revision,
            path: pending.path.clone(),
            result,
        });
        commands.entity(entity).remove::<PendingWrite>();
    }
}

fn drain_orphans(
    mut pending: Populated<
        (
            Entity,
            &EntityTarget<AutoSave<WorkspaceStore>>,
            &mut PendingWrite,
        ),
        With<OrphanWrite>,
    >,
    mut commands: Commands,
) {
    for (entity, target, mut write) in &mut pending {
        let Some(mutex) = write.result.as_mut() else {
            continue;
        };
        let receiver = match mutex.get_mut() {
            Ok(receiver) => receiver,
            Err(poisoned) => poisoned.into_inner(),
        };
        let result = match receiver.try_recv() {
            Ok(result) => {
                write.result = None;
                result
            }
            Err(mpsc::TryRecvError::Empty) => continue,
            Err(mpsc::TryRecvError::Disconnected) => {
                write.result = None;
                Err("Workspace writer stopped before completion".to_string())
            }
        };
        commands.trigger(WriteCompleted {
            capture: write.capture.clone(),
            target: *target,
            revision: write.revision,
            path: write.path.clone(),
            result,
        });
        commands.entity(entity).despawn();
    }
}

fn flush_orphans(
    mut exits: PopulatedMessageReader<AppExit>,
    mut pending: Populated<
        (
            Entity,
            &EntityTarget<AutoSave<WorkspaceStore>>,
            &mut PendingWrite,
        ),
        With<OrphanWrite>,
    >,
    mut commands: Commands,
) {
    exits.clear();
    for (entity, target, mut write) in &mut pending {
        let result = match write.result.take() {
            Some(mutex) => {
                let receiver = match mutex.into_inner() {
                    Ok(receiver) => receiver,
                    Err(poisoned) => poisoned.into_inner(),
                };
                match receiver.recv() {
                    Ok(result) => result,
                    Err(error) => Err(error.to_string()),
                }
            }
            None => Err("workspace writer result already consumed".to_string()),
        };
        commands.trigger(WriteCompleted {
            capture: write.capture.clone(),
            target: *target,
            revision: write.revision,
            path: write.path.clone(),
            result,
        });
        commands.entity(entity).despawn();
    }
}

fn flush_attached(
    mut exits: PopulatedMessageReader<AppExit>,
    mut pending: Populated<(Entity, &mut PendingWrite), With<AutoSave<WorkspaceStore>>>,
    mut commands: Commands,
) {
    exits.clear();
    for (entity, mut write) in &mut pending {
        let result = match write.result.take() {
            Some(mutex) => {
                let receiver = match mutex.into_inner() {
                    Ok(receiver) => receiver,
                    Err(poisoned) => poisoned.into_inner(),
                };
                match receiver.recv() {
                    Ok(result) => result,
                    Err(error) => Err(error.to_string()),
                }
            }
            None => Err("workspace writer result already consumed".to_string()),
        };
        commands.trigger(WriteCompleted {
            capture: write.capture.clone(),
            target: EntityTarget::new(entity),
            revision: write.revision,
            path: write.path.clone(),
            result,
        });
        commands.entity(entity).remove::<PendingWrite>();
    }
}
