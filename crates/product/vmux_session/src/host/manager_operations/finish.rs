use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{
    ArchivedAt, EntityTarget, OperationRetained, OperationState, OperationTarget, Uuid,
};

use super::{
    ArchiveOperation, CleanupOperation, Dispatched, FinishSet, JournalCommitted, NativeAttempt,
    NativeCompleted, PresentationExpired, RestoreOperation, StageOperation,
};
use crate::model::ArchiveWritePending;
use crate::{ProviderArchive, ProviderKind, ProviderSessionId, Session, SessionId};

pub(super) struct FinishPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FinishStep {
    Signals,
    Operations,
}

impl Plugin for FinishPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (FinishStep::Signals, FinishStep::Operations)
                .chain()
                .in_set(FinishSet),
        )
        .add_systems(
            Update,
            (
                (bind_native, native, journal)
                    .chain()
                    .in_set(FinishStep::Signals),
                (stage, archive, cleanup, restore)
                    .chain()
                    .in_set(FinishStep::Operations),
            ),
        );
    }
}

fn journal(
    mut commits: MessageReader<crate::mutation::Committed>,
    mut rejected: MessageReader<crate::mutation::Rejected>,
    operations: Query<(Entity, &Uuid), Or<(With<StageOperation>, With<ArchiveOperation>)>>,
    mut commands: Commands,
) {
    for commit in commits.read() {
        for (entity, id) in &operations {
            if id.0 == commit.operation {
                commands.entity(entity).insert(JournalCommitted);
            }
        }
    }
    for rejection in rejected.read() {
        for (entity, id) in &operations {
            if id.0 == rejection.operation {
                commands.entity(entity).insert(OperationState::Failed);
            }
        }
    }
}

fn bind_native(
    operations: Populated<
        (
            Entity,
            &ArchiveOperation,
            &ProviderKind,
            &ProviderSessionId,
            &OperationState,
        ),
        (With<Dispatched>, Without<NativeAttempt>),
    >,
    pending_writes: Query<
        (
            &ProviderKind,
            &ProviderSessionId,
            Has<ArchivedAt>,
            &ArchiveWritePending,
        ),
        With<ProviderArchive>,
    >,
    mut commands: Commands,
) {
    for (entity, operation, kind, id, state) in &operations {
        if !operation.native || *state != OperationState::Running {
            continue;
        }
        let mut selected = None;
        for (write_kind, write_id, archived, pending) in &pending_writes {
            if write_kind != kind || write_id != id {
                continue;
            }
            if selected.is_some() {
                selected = None;
                break;
            }
            selected = Some((pending.revision, archived));
        }
        if let Some((revision, archived)) = selected
            && archived == operation.archived
        {
            commands.entity(entity).insert(NativeAttempt(revision));
        }
    }
}

fn native(
    mut results: PopulatedMessageReader<crate::ProviderArchiveCompleted>,
    operations: Query<(
        Entity,
        &NativeAttempt,
        &ArchiveOperation,
        &ProviderKind,
        &ProviderSessionId,
    )>,
    mut commands: Commands,
) {
    for result in results.read() {
        for (entity, attempt, operation, kind, id) in &operations {
            if attempt.0 == result.revision
                && kind == &result.kind
                && id == &result.id
                && operation.archived == result.archived
            {
                commands
                    .entity(entity)
                    .insert(NativeCompleted(result.success));
            }
        }
    }
}

fn stage(
    operations: Populated<
        (
            Entity,
            &StageOperation,
            &OperationState,
            Has<JournalCommitted>,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
        ),
        With<Dispatched>,
    >,
    stages: Query<(&ProviderKind, &ProviderSessionId, &crate::Stage), With<crate::ProviderStage>>,
    mut commands: Commands,
) {
    for (entity, operation, state, committed, kind, id) in &operations {
        if matches!(state, OperationState::Failed | OperationState::Canceled) {
            commands.entity(entity).remove::<OperationRetained>();
            continue;
        }
        if *state != OperationState::Running {
            continue;
        }
        let provider_committed = match (kind, id) {
            (Some(kind), Some(id)) => stages
                .iter()
                .any(|(k, i, stage)| k == kind && i == id && stage.0 == operation.stage),
            _ => false,
        };
        if committed || provider_committed {
            commands
                .entity(entity)
                .insert(OperationState::Succeeded)
                .remove::<OperationRetained>();
        }
    }
}

fn archive(
    operations: Populated<
        (
            Entity,
            &ArchiveOperation,
            &OperationState,
            Has<JournalCommitted>,
            Option<&SessionId>,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
            Has<PresentationExpired>,
            Has<NativeAttempt>,
            Option<&NativeCompleted>,
        ),
        With<Dispatched>,
    >,
    pending_writes: Query<
        (&ProviderKind, &ProviderSessionId),
        (With<ProviderArchive>, With<ArchiveWritePending>),
    >,
    mut commands: Commands,
) {
    for (entity, operation, state, committed, local, kind, id, expired, attempt, outcome) in
        &operations
    {
        if !expired {
            continue;
        }
        if operation.native && attempt && outcome.is_none() {
            continue;
        }
        if matches!(state, OperationState::Canceled | OperationState::Failed) {
            commands.entity(entity).remove::<OperationRetained>();
            continue;
        }
        if *state != OperationState::Running || local.is_some() && !committed {
            continue;
        }
        if operation.native {
            if let Some(outcome) = outcome {
                commands
                    .entity(entity)
                    .insert(if outcome.0 {
                        OperationState::Succeeded
                    } else {
                        OperationState::Failed
                    })
                    .remove::<OperationRetained>();
                continue;
            }
            if !attempt {
                commands
                    .entity(entity)
                    .insert(OperationState::Canceled)
                    .remove::<OperationRetained>();
                continue;
            }
        }
        if let (Some(kind), Some(id)) = (kind, id)
            && pending_writes
                .iter()
                .filter(|(write_kind, write_id)| *write_kind == kind && *write_id == id)
                .count()
                == 1
        {
            continue;
        }
        commands
            .entity(entity)
            .insert(OperationState::Succeeded)
            .remove::<OperationRetained>();
    }
}

fn cleanup(
    operations: Populated<
        (
            Entity,
            &OperationState,
            Option<&OperationTarget>,
            Option<&ProviderKind>,
            Option<&ProviderSessionId>,
        ),
        (With<CleanupOperation>, With<Dispatched>),
    >,
    sessions: Query<(), With<Session>>,
    tombstones: crate::ProviderSessionTombstones,
    mut commands: Commands,
) {
    for (entity, state, session, kind, id) in &operations {
        if *state != OperationState::Running {
            continue;
        }
        if session.is_some_and(|target| sessions.contains(target.entity())) {
            continue;
        }
        if let (Some(kind), Some(id)) = (kind, id)
            && !tombstones.contains(&kind.0, &id.0)
        {
            continue;
        }
        commands
            .entity(entity)
            .insert(OperationState::Succeeded)
            .remove::<OperationRetained>();
    }
}

fn restore(
    operations: Populated<
        (
            Entity,
            &OperationState,
            &EntityTarget<crate::ProviderSessionTombstone>,
        ),
        (With<RestoreOperation>, With<Dispatched>),
    >,
    tombstones: Query<(), With<crate::ProviderSessionTombstone>>,
    mut commands: Commands,
) {
    for (entity, state, target) in &operations {
        if *state == OperationState::Running
            && !tombstones.contains(vmux_ecs::EntityTargetOps(*target).entity())
        {
            commands
                .entity(entity)
                .insert(OperationState::Succeeded)
                .remove::<OperationRetained>();
        }
    }
}
