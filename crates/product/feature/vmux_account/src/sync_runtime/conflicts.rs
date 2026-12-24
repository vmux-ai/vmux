use std::marker::PhantomData;
use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use rusqlite::{Connection, TransactionBehavior, params};
use uuid::Uuid;
use vmux_ecs::record::{Deleted, Record};
use vmux_ecs::{JobWake, Operation, OperationState, Revision, Uuid as Id};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane,
};

use super::store::{SyncDb, SyncTx};
use super::{
    Adoption, Busy, Conflict, Context, ImportRequest, KeepLocalRequest, Outbound, Refresh,
    RemoteProfile, SyncPhase, TaskOwner, TaskResultFilter, UseRemoteRequest,
};
use crate::mutations::{ImportProfileRequest, MutationCompleted, RemoteRenameRequest, Target};
use crate::sync::{CheckpointChange, ExpectedScope, Origin, Pending};
use crate::{Account, Location, Owner, Profile, Root};

pub(super) struct ConflictsPlugin;

impl bevy_app::Plugin for ConflictsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(BlockingTaskPlugin::<ReplaceOutcome>::default())
            .add_observer(wake::<Replace>)
            .add_systems(
                Update,
                submit_replace
                    .in_set(JobSet::Submit)
                    .run_if(any_with_component::<Replace>),
            )
            .add_systems(
                Update,
                (
                    resolve_local.run_if(on_message::<KeepLocalRequest>),
                    resolve_remote.run_if(on_message::<UseRemoteRequest>),
                    import_remote.run_if(on_message::<ImportRequest>),
                    receive_resolution.run_if(
                        any_with_component::<ReplaceOutcome>
                            .or_else(any_with_component::<BlockingTaskFailed<ReplaceOutcome>>),
                    ),
                    finish_adoption
                        .run_if(on_message::<MutationCompleted>)
                        .run_if(any_with_component::<Adopting>),
                )
                    .chain()
                    .in_set(SyncPhase::Conflicts),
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
    pending: Query<
        (Entity, &Replace, Option<&ChildOf>, &OperationState),
        (
            With<Operation>,
            Without<BlockingTaskRunning<ReplaceOutcome>>,
        ),
    >,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Replace>();
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> Result<(), String> {
                let mut db = SyncDb(
                    Connection::open(job.data.join("accounts.sqlite"))
                        .map_err(|error| error.to_string())?,
                );
                db.ensure_schema()?;
                let transaction = db
                    .0
                    .transaction_with_behavior(TransactionBehavior::Immediate)
                    .map_err(|error| error.to_string())?;
                let tx = SyncTx(&transaction);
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
                let conflict = tx
                    .entry(&job.pending.origin, job.conflict_id)?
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
                tx.enqueue(&job.pending)?;
                transaction.commit().map_err(|error| error.to_string())
            })();
            ReplaceOutcome(Some(result))
        }) {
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

fn wake<T: Component>(_input: On<Add<T>>, wake: Option<Res<JobWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

fn resolve_local(
    mut requests: MessageReader<KeepLocalRequest>,
    context: Context,
    roots: Query<&Location, With<Root>>,
    conflicts: Query<
        '_,
        '_,
        (
            Entity,
            &'static ChildOf,
            &'static Target,
            &'static Origin,
            &'static Conflict,
            &'static Id,
            Has<Busy>,
        ),
        With<Outbound>,
    >,
    profiles: Query<(&Id, &Name, &Revision, &Owner), With<Profile>>,
    accounts: Query<&ChildOf, With<Account>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Some(scope) = context.scope(request.root) else {
            continue;
        };
        if scope.binding_revision != request.binding_revision
            || !context.accepts_scope(request.root, &scope)
            || context
                .profile(request.root, request.profile_id, &scope.origin)
                .is_none()
        {
            continue;
        }
        let origin = &scope.origin;
        let Ok(path) = roots.get(request.root) else {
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
        if base != request.remote_revision {
            continue;
        }
        for (id, name, revision, owner) in &profiles {
            if id.0 != request.profile_id.to_string()
                || !accounts
                    .get(owner.0)
                    .is_ok_and(|account| account.parent() == request.root)
                || name.as_str().len() > 256
                || revision.0 != request.local_revision
            {
                continue;
            }
            let pending = Pending {
                operation_id: Uuid::new_v4(),
                profile_id: request.profile_id,
                origin: origin.clone(),
                local_revision: revision.0,
                name: Some(name.as_str().into()),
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
}

fn resolve_remote(
    mut requests: MessageReader<UseRemoteRequest>,
    context: Context,
    conflicts: Query<
        '_,
        '_,
        (
            Entity,
            &'static ChildOf,
            &'static Target,
            &'static Origin,
            &'static Conflict,
            &'static Id,
            Has<Busy>,
        ),
        With<Outbound>,
    >,
    profiles: Query<(&Id, &Name, &Revision, &Owner), With<Profile>>,
    accounts: Query<&ChildOf, With<Account>>,
    mut rename: Adoption,
    mut commands: Commands,
) {
    for request in requests.read() {
        let Some(scope) = context.scope(request.root) else {
            continue;
        };
        if scope.binding_revision != request.binding_revision
            || !context.accepts_scope(request.root, &scope)
            || context
                .profile(request.root, request.profile_id, &scope.origin)
                .is_none()
        {
            continue;
        }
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
        let Some((_, local_name, local_revision, _)) = profiles.iter().find(|(id, _, _, owner)| {
            id.0 == request.profile_id.to_string()
                && accounts
                    .get(owner.0)
                    .is_ok_and(|parent| parent.parent() == request.root)
        }) else {
            continue;
        };
        let (remote, name) = match &conflict.0 {
            Some(record) => match super::RemoteProfileRecord(record).name(scope.origin.account) {
                Ok(name) => (record.revision, name),
                Err(_) => continue,
            },
            None => (0, None),
        };
        if remote != request.remote_revision || local_revision.0 != request.local_revision {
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
            name: name.unwrap_or_else(|| local_name.as_str().into()),
            scope,
            checkpoint: CheckpointChange {
                remote_revision: remote,
                through_local_revision: local_revision.0,
                deleted,
                resolves: Some(request.conflict_id),
            },
        });
    }
}

fn import_remote(
    mut requests: MessageReader<ImportRequest>,
    context: Context,
    remote: Query<
        '_,
        '_,
        (
            &'static ChildOf,
            &'static Id,
            &'static Name,
            &'static Revision,
            &'static Origin,
        ),
        (With<RemoteProfile>, Without<Deleted>),
    >,
    mut imports: MessageWriter<ImportProfileRequest>,
    wake: Option<Res<JobWake>>,
) {
    for request in requests.read() {
        let Some(scope) = context.scope(request.root) else {
            continue;
        };
        if scope.binding_revision != request.binding_revision
            || !context.accepts_scope(request.root, &scope)
        {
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
    mut replaced: Query<
        (
            Entity,
            Option<&mut ReplaceOutcome>,
            Option<&BlockingTaskFailed<ReplaceOutcome>>,
            &TaskOwner<ReplaceOutcome>,
            Option<&ChildOf>,
        ),
        TaskResultFilter<ReplaceOutcome>,
    >,
    mut commands: Commands,
) {
    for (entity, outcome, failed, owner, parent) in &mut replaced {
        if owner.0 != parent.map(ChildOf::parent) {
            commands.entity(entity).remove::<(
                ReplaceOutcome,
                BlockingTaskFailed<ReplaceOutcome>,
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
                BlockingTaskFailed<ReplaceOutcome>,
                TaskOwner<ReplaceOutcome>,
                Replace,
            )>();
        }
    }
}

fn finish_adoption(
    mut completions: MessageReader<MutationCompleted>,
    pending: Query<(Entity, &ChildOf, &Adopting)>,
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
