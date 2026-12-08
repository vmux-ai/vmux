use std::path::PathBuf;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::record::Record;
use vmux_ecs::{JobWake, Uuid as Id};
use vmux_feature::Definition;
use vmux_job::{Job, JobPlugin, JobRequest, JobResult};

use super::{
    Attempts, Busy, Context, Delayed, Enumerated, Outbound, Pause, ProfileSyncFlag, Refresh,
    RemoteDeleted, RemoteRevision, Results, SyncPhase, SyncedRevision,
};
use crate::driver::sync_store::Store;
use crate::mutations::{NoUpload, WriteRequest};
use crate::sync::{Checkpoint, Origin, Pending};
use crate::{Account, Owner, Profile, Root, Set, SyncEnabled};

pub(super) struct SettlementPlugin;

impl bevy_app::Plugin for SettlementPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            JobPlugin::<Acknowledge>::default(),
            JobPlugin::<SaveConflict>::default(),
        ))
        .add_observer(wake::<Acknowledge>)
        .add_observer(wake::<SaveConflict>)
        .add_systems(Update, define.before(vmux_feature::Set::Accept))
        .add_systems(Update, outbox.after(Set::Write).before(Set::Dispatch))
        .add_systems(
            Update,
            (resume, reset, receive_ack, receive_conflict, retry_conflict)
                .chain()
                .in_set(SyncPhase::Settlement),
        );
    }
}

#[derive(Clone)]
pub(super) struct Acknowledge {
    pub(super) data: PathBuf,
    pub(super) origin: Origin,
    pub(super) receipt: vmux_ecs::record::Receipt,
}

impl Job for Acknowledge {
    type Output = Result<Checkpoint, String>;
    fn run(self) -> Self::Output {
        Store::acknowledge(&self.data, &self.origin, &self.receipt)
    }
}

#[derive(Component, Clone)]
pub(super) struct SaveConflict {
    pub(super) data: PathBuf,
    pub(super) origin: Origin,
    pub(super) operation: Uuid,
    pub(super) current: Option<Record>,
}

impl Job for SaveConflict {
    type Output = Result<(), String>;
    fn run(self) -> Self::Output {
        Store::conflicted(&self.data, &self.origin, self.operation, self.current)
    }
}

fn wake<J: Job>(_input: On<Add<JobRequest<J>>>, wake: Option<Res<JobWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

fn define(
    providers: Query<Entity, With<vmux_feature::ReleaseProvider>>,
    scopes: Query<Entity, With<vmux_feature::InstallationScope>>,
    sources: Query<
        (Entity, &vmux_feature::manifest::FeatureManifest),
        With<vmux_feature::manifest::FeatureManifestOwner<crate::Feature>>,
    >,
    flags: Query<(), With<ProfileSyncFlag>>,
    mut commands: Commands,
) {
    if !flags.is_empty() {
        return;
    }
    let Ok(provider) = providers.single() else {
        return;
    };
    let Ok(scope) = scopes.single() else {
        return;
    };
    let Ok((source, manifest)) = sources.single() else {
        return;
    };
    let (index, declaration) = vmux_feature::manifest::FeatureManifestOps(manifest)
        .flag("profile.sync")
        .expect("Profile sync declaration");
    commands.spawn((
        ProfileSyncFlag,
        Definition::bundle(provider, source, index, scope, declaration),
    ));
}

fn outbox(
    mut requests: MessageMutator<WriteRequest>,
    context: Context,
    profiles: Query<(&Id, &Owner, Option<&SyncEnabled>), With<Profile>>,
    accounts: Query<&ChildOf, With<Account>>,
    excluded: Query<(), With<NoUpload>>,
) {
    for request in requests.read() {
        if excluded.contains(request.entity) {
            continue;
        }
        let Some((origin, _)) = context.origin(request.root) else {
            continue;
        };
        let Some(record) = request
            .records
            .iter()
            .find(|record| record.id == request.target_id)
        else {
            continue;
        };
        if !record
            .components
            .iter()
            .any(|component| component.key == "profile")
        {
            continue;
        }
        let enabled = record
            .components
            .iter()
            .find(|component| component.key == "profile_sync")
            .and_then(|component| component.value.as_bool());
        let mut consent = enabled.unwrap_or(false);
        for (id, owner, sync) in &profiles {
            if id.0 == request.target_id.to_string()
                && accounts
                    .get(owner.0)
                    .is_ok_and(|account| account.parent() == request.root)
            {
                consent = enabled.unwrap_or(sync.is_some_and(|sync| sync.0));
            }
        }
        if !consent {
            continue;
        }
        let name = record
            .components
            .iter()
            .find(|component| component.key == "name")
            .and_then(|component| component.value.as_str())
            .map(str::to_string);
        if !record.deleted
            && name
                .as_ref()
                .is_none_or(|name| name.chars().count() > 256 || name.trim().is_empty())
        {
            continue;
        }
        request.outbound = Some(Pending {
            operation_id: request.operation_id,
            profile_id: record.id,
            origin,
            local_revision: record.revision,
            name,
            base_revision: None,
            conflict: None,
            conflicted: false,
        });
    }
}

fn resume(mut results: Results<Pause>, mut commands: Commands) {
    for (entity, _, owner, parent) in &mut results {
        if !vmux_job::JobOwnerOps(owner).accepts(parent) {
            continue;
        }
        if let Some(parent) = parent {
            commands
                .entity(parent.parent())
                .remove::<Delayed>()
                .remove::<Enumerated>();
        }
        commands.entity(entity).despawn();
    }
}

fn reset(
    roots: Query<Entity, With<Root>>,
    context: Context,
    profiles: Query<(Entity, &Owner, &Origin), With<Profile>>,
    accounts: Query<&ChildOf, With<Account>>,
    mut commands: Commands,
) {
    for root in &roots {
        let current = context.origin(root);
        for (entity, owner, origin) in &profiles {
            if !accounts
                .get(owner.0)
                .is_ok_and(|parent| parent.parent() == root)
                || current
                    .as_ref()
                    .is_some_and(|(current, _)| current == origin)
            {
                continue;
            }
            commands
                .entity(entity)
                .remove::<Origin>()
                .remove::<RemoteRevision>()
                .remove::<SyncedRevision>()
                .remove::<RemoteDeleted>();
        }
        if current.is_none() {
            commands.entity(root).remove::<Origin>();
        }
    }
}

fn receive_ack(
    mut results: Results<Acknowledge>,
    requests: Query<&Origin, With<Outbound>>,
    attempts: Query<&Attempts>,
    context: Context,
    profiles: Query<(Entity, &Id, &Owner), With<Profile>>,
    accounts: Query<&ChildOf, With<Account>>,
    mut commands: Commands,
) {
    for (entity, mut result, owner, parent) in &mut results {
        if !vmux_job::JobOwnerOps(owner).accepts(parent) {
            continue;
        }
        let value = std::mem::replace(&mut result.0, Err("consumed".into()));
        if let Ok(Ok(checkpoint)) = value {
            if let Some(parent) = parent {
                let root = parent.parent();
                if let Ok(request) = requests.get(entity)
                    && context
                        .origin(root)
                        .is_some_and(|(origin, _)| origin == *request)
                {
                    for (profile, id, owner) in &profiles {
                        if id.0 == checkpoint.profile_id.to_string()
                            && accounts
                                .get(owner.0)
                                .is_ok_and(|parent| parent.parent() == root)
                        {
                            let mut profile = commands.entity(profile);
                            profile.insert((
                                request.clone(),
                                RemoteRevision(checkpoint.remote_revision),
                                SyncedRevision(checkpoint.local_revision),
                            ));
                            if checkpoint.deleted {
                                profile.insert(RemoteDeleted);
                            } else {
                                profile.remove::<RemoteDeleted>();
                            }
                        }
                    }
                }
                commands.entity(root).insert(Refresh);
            }
            commands.entity(entity).despawn();
        } else {
            let count = Attempts(
                attempts
                    .get(entity)
                    .map_or(1, |value| value.0.saturating_add(1)),
            );
            let duration = super::RetryBackoff(&count).delay();
            commands
                .entity(entity)
                .remove::<JobResult<Acknowledge>>()
                .remove::<JobRequest<Acknowledge>>()
                .insert((Busy, count, Pause { duration }));
        }
    }
}

fn receive_conflict(
    mut results: Results<SaveConflict>,
    attempts: Query<&Attempts>,
    mut commands: Commands,
) {
    for (entity, mut result, owner, parent) in &mut results {
        if !vmux_job::JobOwnerOps(owner).accepts(parent) {
            continue;
        }
        let value = std::mem::replace(&mut result.0, Err("consumed".into()));
        let mut target = commands.entity(entity);
        target
            .remove::<JobResult<SaveConflict>>()
            .remove::<JobRequest<SaveConflict>>();
        if matches!(value, Ok(Ok(()))) {
            target
                .remove::<Busy>()
                .remove::<Attempts>()
                .remove::<SaveConflict>();
        } else {
            let count = Attempts(
                attempts
                    .get(entity)
                    .map_or(1, |value| value.0.saturating_add(1)),
            );
            let duration = super::RetryBackoff(&count).delay();
            target.insert((Busy, count, Pause { duration }));
        }
    }
}

fn retry_conflict(pending: ConflictRetries<'_, '_>, mut commands: Commands) {
    for (entity, request) in &pending {
        commands.entity(entity).insert(JobRequest(request.clone()));
    }
}

type ConflictRetries<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static SaveConflict),
    (
        With<Busy>,
        Without<JobRequest<SaveConflict>>,
        Without<Delayed>,
        Without<Pause>,
    ),
>;
