use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use rusqlite::{Connection, TransactionBehavior, params};
use uuid::Uuid;
use vmux_ecs::record::{Deleted, Record};
use vmux_ecs::{JobWake, Operation, OperationState, Revision, Uuid as Id, WakeOnAddPlugin};
use vmux_job::{
    JobSet, Lane, WorkerRuntime, WorkerTaskFailed, WorkerTaskPlugin, WorkerTaskRunning,
    WorkerTaskSpawned,
};

use super::store::{PendingEnqueued, PendingRecord, SyncDb, SyncTx};
use super::{
    Busy, Conflict, ImportRequest, KeepLocalRequest, Outbound, ProfileContext, Refresh,
    RemoteProfile, SyncPhase, SyncSession, TaskOwner, UseRemoteRequest,
};
use crate::mutations::{
    ImportProfileRequest, MutationCompleted, Proposal, RemoteRenameRequest, Target,
};
use crate::sync::{CheckpointChange, ExpectedScope, Origin, Pending};
use crate::{Location, Profile, Root, SyncEnabled};

pub(super) struct ConflictsPlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ConflictsPhase {
    Request,
    Complete,
}

impl bevy_app::Plugin for ConflictsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WorkerTaskPlugin::<ReplaceOutcome>::default(),
            WakeOnAddPlugin::<Replace>::default(),
        ))
        .configure_sets(
            Update,
            (ConflictsPhase::Request, ConflictsPhase::Complete)
                .chain()
                .in_set(SyncPhase::Conflicts),
        )
        .add_systems(Update, submit_replace.in_set(JobSet::Submit))
        .add_systems(
            Update,
            (resolve_local, resolve_remote, import_remote)
                .chain()
                .in_set(ConflictsPhase::Request),
        )
        .add_systems(
            Update,
            (receive_resolution, finish_adoption)
                .chain()
                .in_set(ConflictsPhase::Complete),
        );
    }
}

#[derive(Component)]
struct Adopting(Uuid);

#[derive(Component, Clone)]
struct Replace {
    data: PathBuf,
    pending: Pending,
    scope: ExpectedScope,
    conflict_id: Uuid,
}

#[derive(Component)]
struct ReplaceOutcome(Option<Result<(), String>>);

fn submit_replace(
    pending: Populated<
        (Entity, &Replace, Option<&ChildOf>, &OperationState),
        (With<Operation>, Without<WorkerTaskRunning<ReplaceOutcome>>),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Replace>();
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((&*runtime, wake.as_deref(), &mut commands, entity, Lane::Short, move |_| {
            let result = (|| -> Result<(), String> {
                let mut db = SyncDb::try_from(
                    Connection::open(job.data.join("accounts.sqlite"))
                        .map_err(|error| error.to_string())?,
                )?;
                let transaction = db
                    .0
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(|error| error.to_string())?;
                let account_json: String = transaction
                    .query_row(
                        "select value from records where id=?1",
                        [job.scope.account_id.to_string()],
                        |row| row.get(0),
                    )
                    .map_err(|error| error.to_string())?;
                let account: Record =
                    serde_json::from_str(&account_json).map_err(|error| error.to_string())?;
                let binding = account
                    .components
                    .iter()
                    .find(|value| value.key == "account_binding" && value.version == 1)
                    .and_then(|value| {
                        serde_json::from_value::<crate::Binding>(value.value.clone()).ok()
                    });
                let conflict = PendingRecord::try_from((
                    SyncTx(&transaction),
                    &job.pending.origin,
                    job.conflict_id,
                ))?
                .0
                .ok_or("Profile conflict changed")?;
                let profile_json: String = transaction
                    .query_row(
                        "select value from records where id=?1",
                        [job.pending.profile_id.to_string()],
                        |row| row.get(0),
                    )
                    .map_err(|error| error.to_string())?;
                let profile: Record =
                    serde_json::from_str(&profile_json).map_err(|error| error.to_string())?;
                let account_id = Id(account.id.to_string());
                let conflict_rev = conflict.conflict.as_ref().map_or(0, |r| r.revision);
                let unchanged = job.scope == (&account_id, binding.as_ref(), account.revision)
                    && profile.revision == job.pending.local_revision
                    && profile.scope_id == job.scope.account_id
                    && conflict.conflicted
                    && conflict.profile_id == job.pending.profile_id
                    && conflict_rev == job.pending.base_revision.unwrap_or(0);
                if !unchanged {
                    return Err("Profile or Account changed before conflict resolution".into());
                }
                transaction
                    .execute(
                        "delete from profile_outbox where profile_id=?1 and server=?2 and account_id=?3 and json_extract(value,'$.local_revision') <= ?4",
                        params![
                            job.pending.profile_id.to_string(),
                            job.pending.origin.server,
                            job.pending.origin.account.to_string(),
                            job.pending.local_revision
                        ],
                    )
                    .map_err(|error| error.to_string())?;
                PendingEnqueued::try_from((SyncTx(&transaction), &job.pending))?;
                transaction.commit().map_err(|error| error.to_string())
            })();
            ReplaceOutcome(Some(result))
        })).0 {
            commands
                .entity(entity)
                .try_remove::<Replace>()
                .try_insert((
                    OperationState::Running,
                    TaskOwner::<ReplaceOutcome>(parent.map(ChildOf::parent), PhantomData),
                ));
        }
    }
}

fn resolve_local(
    mut requests: PopulatedMessageReader<KeepLocalRequest>,
    roots: Query<(&Location, &SyncSession), With<Root>>,
    conflicts: Query<
        (
            Entity,
            &ChildOf,
            &Target,
            &Origin,
            &Conflict,
            &Id,
            Has<Busy>,
        ),
        With<Outbound>,
    >,
    profiles: Query<ProfileContext, (With<Profile>, Without<Proposal>)>,
    selections: Query<(&ChildOf, &Target, &SyncEnabled), With<Operation>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok((path, session)) = roots.get(request.root) else {
            continue;
        };
        let Some(scope) = session.scope.as_ref() else {
            continue;
        };
        if session.connection.is_none() || scope.binding_revision != request.binding_revision {
            continue;
        }
        if selections.iter().any(|(parent, target, enabled)| {
            parent.parent() == request.root && target.0 == request.profile_id && !enabled.0
        }) {
            continue;
        }
        let origin = &scope.origin;
        let target_id = request.profile_id.to_string();
        let Some(profile) = profiles.iter().find(|profile| {
            profile.id.0 == target_id
                && profile.owner.0 == session.account
                && profile.enabled.is_some_and(|enabled| enabled.0)
                && (profile.origin != Some(origin) || !profile.deleted)
        }) else {
            continue;
        };
        let Some((conflict_entity, _, _, _, conflict, _, _)) =
            conflicts
                .iter()
                .find(|(_, parent, target, current, _, id, busy)| {
                    parent.parent() == request.root
                        && target.0 == request.profile_id
                        && *current == origin
                        && id.0 == request.conflict_id.to_string()
                        && !busy
                })
        else {
            continue;
        };
        if conflict.0.as_ref().is_some_and(|record| record.deleted) {
            continue;
        }
        let base = conflict.0.as_ref().map_or(0, |record| record.revision);
        if base != request.remote_revision
            || profile.name.as_str().len() > 256
            || profile.revision.0 != request.local_revision
        {
            continue;
        }
        let pending = Pending {
            operation_id: Uuid::new_v4(),
            profile_id: request.profile_id,
            origin: origin.clone(),
            local_revision: profile.revision.0,
            name: Some(profile.name.as_str().into()),
            base_revision: Some(base),
            conflict: None,
            conflicted: false,
        };
        commands.entity(conflict_entity).insert((
            Busy,
            Replace {
                data: path.0.clone(),
                pending,
                scope: scope.clone(),
                conflict_id: request.conflict_id,
            },
        ));
    }
}

fn resolve_remote(
    mut requests: PopulatedMessageReader<UseRemoteRequest>,
    sessions: Query<&SyncSession, With<Root>>,
    conflicts: Query<
        (
            Entity,
            &ChildOf,
            &Target,
            &Origin,
            &Conflict,
            &Id,
            Has<Busy>,
        ),
        With<Outbound>,
    >,
    profiles: Query<ProfileContext, (With<Profile>, Without<Proposal>)>,
    selections: Query<(&ChildOf, &Target, &SyncEnabled), With<Operation>>,
    mut rename: MessageWriter<RemoteRenameRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Ok(session) = sessions.get(request.root) else {
            continue;
        };
        let Some(scope) = session.scope.clone() else {
            continue;
        };
        if session.connection.is_none() || scope.binding_revision != request.binding_revision {
            continue;
        }
        if selections.iter().any(|(parent, target, enabled)| {
            parent.parent() == request.root && target.0 == request.profile_id && !enabled.0
        }) {
            continue;
        }
        let target_id = request.profile_id.to_string();
        let Some(profile) = profiles.iter().find(|profile| {
            profile.id.0 == target_id
                && profile.owner.0 == session.account
                && profile.enabled.is_some_and(|enabled| enabled.0)
                && (profile.origin != Some(&scope.origin) || !profile.deleted)
        }) else {
            continue;
        };
        let Some((conflict_entity, _, _, _, conflict, _, _)) =
            conflicts
                .iter()
                .find(|(_, parent, target, current, _, id, busy)| {
                    parent.parent() == request.root
                        && target.0 == request.profile_id
                        && **current == scope.origin
                        && id.0 == request.conflict_id.to_string()
                        && !busy
                })
        else {
            continue;
        };
        let (remote, name) = match &conflict.0 {
            Some(record) => match Option::<String>::try_from(super::RemoteProfileRecord(
                record,
                scope.origin.account,
            )) {
                Ok(name) => (record.revision, name),
                Err(_) => continue,
            },
            None => (0, None),
        };
        if remote != request.remote_revision || profile.revision.0 != request.local_revision {
            continue;
        }
        let deleted = name.is_none();
        let operation = Uuid::new_v4();
        commands
            .entity(conflict_entity)
            .insert((Busy, Adopting(operation)));
        rename.write(RemoteRenameRequest {
            root: request.root,
            operation_id: operation,
            profile_id: request.profile_id,
            name: name.unwrap_or_else(|| profile.name.as_str().into()),
            scope,
            checkpoint: CheckpointChange {
                remote_revision: remote,
                through_local_revision: profile.revision.0,
                deleted,
                resolves: Some(request.conflict_id),
            },
        });
        if let Some(wake) = wake.as_deref() {
            wake.0.wake_by_ref();
        }
    }
}

fn import_remote(
    mut requests: PopulatedMessageReader<ImportRequest>,
    sessions: Query<&SyncSession, With<Root>>,
    remote: Query<
        (&ChildOf, &Id, &Name, &Revision, &Origin),
        (With<RemoteProfile>, Without<Deleted>),
    >,
    mut imports: MessageWriter<ImportProfileRequest>,
    wake: Option<Res<JobWake>>,
) {
    for request in requests.read() {
        let Ok(session) = sessions.get(request.root) else {
            continue;
        };
        let Some(scope) = session.scope.as_ref() else {
            continue;
        };
        if session.connection.is_none() || scope.binding_revision != request.binding_revision {
            continue;
        }
        for (parent, id, name, revision, current) in &remote {
            if parent.parent() != request.root
                || id.0 != request.profile_id.to_string()
                || *current != scope.origin
                || revision.0 != request.remote_revision
            {
                continue;
            }
            imports.write(ImportProfileRequest {
                root: request.root,
                operation_id: Uuid::new_v4(),
                profile_id: request.profile_id,
                name: name.as_str().into(),
                scope: scope.clone(),
                checkpoint: CheckpointChange {
                    remote_revision: revision.0,
                    through_local_revision: 0,
                    deleted: false,
                    resolves: None,
                },
            });
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
        }
    }
}

fn receive_resolution(
    mut replaced: Populated<
        (
            Entity,
            Option<&mut ReplaceOutcome>,
            Option<&WorkerTaskFailed<ReplaceOutcome>>,
            &TaskOwner<ReplaceOutcome>,
            Option<&ChildOf>,
        ),
        Or<(With<ReplaceOutcome>, With<WorkerTaskFailed<ReplaceOutcome>>)>,
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, owner, parent) in &mut replaced {
        if owner.0 != parent.map(ChildOf::parent) {
            commands.entity(entity).remove::<(
                ReplaceOutcome,
                WorkerTaskFailed<ReplaceOutcome>,
                TaskOwner<ReplaceOutcome>,
                Replace,
            )>();
            continue;
        }
        if let Some(parent) = parent {
            commands.entity(parent.parent()).insert(Refresh);
        }
        let ok = matches!(
            (outcome.and_then(|mut o| o.0.take()), failed),
            (Some(Ok(())), _)
        );
        if ok {
            commands.entity(entity).despawn();
        } else {
            commands.entity(entity).remove::<(
                Busy,
                ReplaceOutcome,
                WorkerTaskFailed<ReplaceOutcome>,
                TaskOwner<ReplaceOutcome>,
                Replace,
            )>();
        }
    }
}

fn finish_adoption(
    mut completions: PopulatedMessageReader<MutationCompleted>,
    pending: Populated<(Entity, &ChildOf, &Adopting)>,
    mut commands: Commands,
) {
    for completion in completions.read() {
        for (entity, parent, adopting) in &pending {
            if parent.parent() != completion.root || adopting.0 != completion.operation_id {
                continue;
            }
            commands.entity(completion.root).insert(Refresh);
            if completion.result.is_ok() {
                commands.entity(entity).despawn();
            } else {
                commands
                    .entity(entity)
                    .remove::<Adopting>()
                    .remove::<Busy>();
            }
        }
    }
}
