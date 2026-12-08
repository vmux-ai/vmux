use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::record::Deleted;
use vmux_ecs::{JobWake, Revision, Uuid as Id};
use vmux_job::{Job, JobPlugin, JobRequest, JobResult};

use super::{
    Adoption, Busy, Conflict, Context, ImportRequest, KeepLocalRequest, Outbound, Refresh,
    RemoteProfile, Results, SyncPhase, UseRemoteRequest,
};
use crate::driver::sync_store::Store;
use crate::mutations::{ImportProfileRequest, MutationCompleted, RemoteRenameRequest, Target};
use crate::sync::{CheckpointChange, ExpectedScope, Origin, Pending};
use crate::{Account, Location, Owner, Profile, Root};

pub(super) struct ConflictsPlugin;

impl bevy_app::Plugin for ConflictsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(JobPlugin::<Replace>::default())
            .add_observer(wake::<Replace>)
            .add_systems(
                Update,
                (
                    resolve_local,
                    resolve_remote,
                    import_remote,
                    receive_resolution,
                    finish_adoption,
                )
                    .chain()
                    .in_set(SyncPhase::Conflicts),
            );
    }
}

#[derive(Component)]
struct Adopting(Uuid);

#[derive(Clone)]
struct Replace {
    data: PathBuf,
    pending: Pending,
    scope: ExpectedScope,
    conflict_id: Uuid,
}

impl Job for Replace {
    type Output = Result<(), String>;
    fn run(self) -> Self::Output {
        Store::replace_pending(&self.data, &self.pending, &self.scope, self.conflict_id)
    }
}

fn wake<J: Job>(_input: On<Add<JobRequest<J>>>, wake: Option<Res<JobWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

type ResolveLocalConflicts<'w, 's> = Query<
    'w,
    's,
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
>;

type ResolveRemoteConflicts<'w, 's> = Query<
    'w,
    's,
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
>;

type ImportRemoteRemote<'w, 's> = Query<
    'w,
    's,
    (
        &'static ChildOf,
        &'static Id,
        &'static Name,
        &'static Revision,
        &'static Origin,
    ),
    (With<RemoteProfile>, Without<Deleted>),
>;

fn resolve_local(
    mut requests: MessageReader<KeepLocalRequest>,
    context: Context,
    roots: Query<&Location, With<Root>>,
    conflicts: ResolveLocalConflicts<'_, '_>,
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
                || name.as_str().chars().count() > 256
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
                JobRequest(Replace {
                    data: path.0.clone(),
                    pending,
                    scope: scope.clone(),
                    conflict_id: request.conflict_id,
                }),
            ));
        }
    }
}

fn resolve_remote(
    mut requests: MessageReader<UseRemoteRequest>,
    context: Context,
    conflicts: ResolveRemoteConflicts<'_, '_>,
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
    remote: ImportRemoteRemote<'_, '_>,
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

fn receive_resolution(mut replaced: Results<Replace>, mut commands: Commands) {
    for (entity, result, owner, parent) in &mut replaced {
        if !vmux_job::JobOwnerOps(owner).accepts(parent) {
            continue;
        }
        if let Some(parent) = parent {
            commands.entity(parent.parent()).insert(Refresh);
        }
        if result.0.as_ref().is_ok_and(|result| result.is_ok()) {
            commands.entity(entity).despawn();
        } else {
            commands
                .entity(entity)
                .remove::<Busy>()
                .remove::<JobResult<Replace>>()
                .remove::<JobRequest<Replace>>();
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
