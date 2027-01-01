use std::collections::HashSet;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use uuid::Uuid;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{JobWake, Operation, OperationState, Uuid as Id, WakeOnAddPlugin};
use vmux_job::{
    JobSet, Lane, WorkerRuntime, WorkerTaskFailed, WorkerTaskPlugin, WorkerTaskRunning,
    WorkerTaskSpawned,
};
#[cfg(test)]
use vmux_test::Driver;

use super::settlement::{Acknowledge, PendingAcknowledge, PendingSaveConflict, SaveConflict};
use super::store::{PendingRecord, SyncDb, SyncTx};
use super::{
    Attempts, BaseRevision, Busy, Conflict, Delayed, DiscoveryDelayed, DiscoveryPause,
    DiscoverySyncPause, Outbound, Pause, ProfileContext, Refresh, SentOn, SyncPause, SyncPhase,
    SyncSession, TaskOwner,
};
use crate::cloud::transport::Reply;
use crate::mutations::{Proposal, Target};
use crate::sync::{Origin, Pending, UploadRequest};
use crate::wire::{ProfileChange, Response};
use crate::{Location, Profile, Root, SyncEnabled};

#[vmux_ecs::system_set]
enum TransferStage {
    Seal,
    Receive,
    Delay,
}

pub(super) struct TransferPlugin;

impl bevy_app::Plugin for TransferPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<SyncPause>::default(),
            DeadlinePlugin::<DiscoverySyncPause>::default(),
            WorkerTaskPlugin::<SealOutcome>::default(),
            WakeOnAddPlugin::<Seal>::default(),
        ))
        .configure_sets(
            Update,
            (
                TransferStage::Seal,
                TransferStage::Receive,
                TransferStage::Delay,
            )
                .chain()
                .in_set(SyncPhase::Transfer),
        )
        .add_systems(Update, submit_seal.in_set(JobSet::Submit))
        .add_systems(
            Update,
            (
                seal.in_set(TransferStage::Seal),
                (receive_seal, receive_upload)
                    .chain()
                    .in_set(TransferStage::Receive),
                (delay, delay_discovery)
                    .chain()
                    .in_set(TransferStage::Delay),
            ),
        );
    }
}

#[derive(Component)]
struct Sending;

#[derive(Component, Clone)]
pub(super) struct Seal {
    pub(super) data: PathBuf,
    pub(super) origin: Origin,
    pub(super) operation: Uuid,
    pub(super) revision: u64,
}

#[derive(Component)]
pub(super) struct SealOutcome(pub(super) Option<Result<Pending, String>>);

fn submit_seal(
    pending: Populated<
        (Entity, &Seal, Option<&ChildOf>, &OperationState),
        (With<Operation>, Without<WorkerTaskRunning<SealOutcome>>),
    >,
    runtime: Res<WorkerRuntime>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Seal>();
            continue;
        }
        let job = job.clone();
        if WorkerTaskSpawned::from((
            &*runtime,
            wake.as_deref(),
            &mut commands,
            entity,
            Lane::Short,
            move |_| {
                let result = (|| -> Result<Pending, String> {
                    let mut db = SyncDb::try_from(
                        Connection::open(job.data.join("accounts.sqlite"))
                            .map_err(|error| error.to_string())?,
                    )?;
                    let transaction =
                        db.0.transaction_with_behavior(TransactionBehavior::Immediate)
                            .map_err(|error| error.to_string())?;
                    let mut pending = PendingRecord::try_from((
                        SyncTx(&transaction),
                        &job.origin,
                        job.operation,
                    ))?
                    .0
                    .ok_or("outbound operation disappeared")?;
                    if pending.base_revision.is_none() {
                        let remote_revision = transaction
                            .query_row(
                                SyncTx::STATE_SQL,
                                params![
                                    pending.profile_id.to_string(),
                                    job.origin.server,
                                    job.origin.account.to_string()
                                ],
                                |row| row.get::<_, u64>(0),
                            )
                            .optional()
                            .map_err(|error| error.to_string())?
                            .unwrap_or(0);
                        if remote_revision != job.revision {
                            return Err("Profile checkpoint changed before dispatch".into());
                        }
                        pending.base_revision = Some(job.revision);
                        let value =
                            serde_json::to_string(&pending).map_err(|error| error.to_string())?;
                        transaction
                            .execute(
                                "update profile_outbox set value=?2 where id=?1",
                                params![pending.operation_id.to_string(), value],
                            )
                            .map_err(|error| error.to_string())?;
                    }
                    transaction.commit().map_err(|error| error.to_string())?;
                    Ok(pending)
                })();
                SealOutcome(Some(result))
            },
        ))
        .0
        {
            commands.entity(entity).try_remove::<Seal>().try_insert((
                OperationState::Running,
                TaskOwner::<SealOutcome>(parent.map(ChildOf::parent), PhantomData),
            ));
        }
    }
}

#[derive(QueryData)]
#[query_data(mutable)]
struct SealResult {
    entity: Entity,
    outcome: Option<&'static mut SealOutcome>,
    failed: Option<&'static WorkerTaskFailed<SealOutcome>>,
    owner: &'static TaskOwner<SealOutcome>,
    parent: Option<&'static ChildOf>,
    sent: Option<&'static SentOn>,
    origin: Option<&'static Origin>,
    attempts: Option<&'static Attempts>,
}

fn seal(
    pending: Populated<
        (Entity, &ChildOf, &Id, &Target, &Origin, &vmux_ecs::Order),
        (
            With<Outbound>,
            Without<Busy>,
            Without<Conflict>,
            Without<Delayed>,
        ),
    >,
    busy: Query<(&ChildOf, &Origin), (With<Outbound>, With<Busy>)>,
    roots: Query<(&Location, Option<&SyncSession>), With<Root>>,
    profiles: Query<ProfileContext, (With<Profile>, Without<Proposal>)>,
    selections: Query<(&ChildOf, &Target, &SyncEnabled), With<Operation>>,
    conflicts: Query<(&ChildOf, &Target, &Origin), (With<Outbound>, With<Conflict>)>,
    mut commands: Commands,
) {
    let mut ordered: Vec<_> = pending.iter().collect();
    ordered.sort_by_key(|item| item.5.0);
    let mut active = HashSet::new();
    for (owner, origin) in &busy {
        if roots
            .get(owner.parent())
            .ok()
            .and_then(|(_, session)| session)
            .is_some_and(|session| session.origin == *origin)
        {
            active.insert(owner.parent());
        }
    }
    for (entity, parent, id, target, origin, _) in ordered {
        let root = parent.parent();
        if active.contains(&root) {
            continue;
        }
        let Ok((path, Some(session))) = roots.get(root) else {
            continue;
        };
        let Some(connection) = session.connection else {
            continue;
        };
        if session.origin != *origin {
            continue;
        }
        if conflicts.iter().any(|(parent, conflicting, current)| {
            parent.parent() == root && conflicting.0 == target.0 && *current == *origin
        }) {
            continue;
        }
        if selections.iter().any(|(parent, profile, enabled)| {
            parent.parent() == root && profile.0 == target.0 && !enabled.0
        }) {
            continue;
        }
        let target_id = target.0.to_string();
        let Some(profile) = profiles.iter().find(|profile| {
            profile.id.0 == target_id
                && profile.owner.0 == session.account
                && profile.enabled.is_some_and(|enabled| enabled.0)
                && (profile.origin != Some(origin) || !profile.deleted)
        }) else {
            continue;
        };
        let revision = if profile.origin == Some(origin) {
            profile.remote.map_or(0, |r| r.0)
        } else {
            0
        };
        let Ok(operation) = id.0.parse() else {
            continue;
        };
        commands.entity(entity).insert((
            Busy,
            SentOn {
                connection,
                binding_revision: session.binding_revision,
            },
            Seal {
                data: path.0.clone(),
                origin: origin.clone(),
                operation,
                revision,
            },
        ));
        active.insert(root);
    }
}

fn receive_seal(
    mut results: Populated<
        SealResult,
        Or<(With<SealOutcome>, With<WorkerTaskFailed<SealOutcome>>)>,
    >,
    sessions: Query<&SyncSession, With<Root>>,
    profiles: Query<ProfileContext, (With<Profile>, Without<Proposal>)>,
    selections: Query<(&ChildOf, &Target, &SyncEnabled), With<Operation>>,
    mut requests: MessageWriter<UploadRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for mut item in &mut results {
        let entity = item.entity;
        commands.entity(entity).remove::<(
            SealOutcome,
            WorkerTaskFailed<SealOutcome>,
            TaskOwner<SealOutcome>,
            Seal,
        )>();
        if item.owner.0 != item.parent.map(ChildOf::parent) {
            continue;
        }
        let value = match (item.outcome.as_deref_mut(), item.failed) {
            (Some(outcome), _) => outcome.0.take().unwrap_or_else(|| Err("consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let (Some(parent), Some(sent), Some(origin)) = (item.parent, item.sent, item.origin) else {
            continue;
        };
        let root = parent.parent();
        let mut dispatched = false;
        if let Ok(entry) = value
            && let Some(base_revision) = entry.base_revision
            && let Ok(session) = sessions.get(root)
            && session.connection == Some(sent.connection)
            && session.origin == *origin
            && session.binding_revision == sent.binding_revision
            && !selections.iter().any(|(parent, target, enabled)| {
                parent.parent() == root && target.0 == entry.profile_id && !enabled.0
            })
            && profiles.iter().any(|profile| {
                profile.id.0 == entry.profile_id.to_string()
                    && profile.owner.0 == session.account
                    && profile.enabled.is_some_and(|enabled| enabled.0)
                    && (profile.origin != Some(origin) || !profile.deleted)
            })
        {
            requests.write(UploadRequest {
                entity,
                connection: sent.connection,
                change: ProfileChange {
                    operation_id: entry.operation_id,
                    id: entry.profile_id,
                    base_revision,
                    name: entry.name,
                },
            });
            if let Some(wake) = &wake {
                wake.0.wake_by_ref();
            }
            commands
                .entity(entity)
                .insert((Sending, BaseRevision(entry.base_revision)));
            dispatched = true;
        }
        if !dispatched {
            let count = Attempts(item.attempts.map_or(0, |value| value.0.saturating_add(1)));
            let delay = Duration::from(&count);
            commands
                .entity(entity)
                .remove::<Busy>()
                .insert((count, Pause { duration: delay }));
            commands.entity(root).insert(Refresh);
        }
    }
}

fn receive_upload(
    mut pending: Populated<
        (
            Entity,
            &ChildOf,
            &Id,
            &Target,
            &Origin,
            &SentOn,
            &BaseRevision,
            &mut Reply,
        ),
        With<Sending>,
    >,
    roots: Query<(&Location, Option<&SyncSession>), With<Root>>,
    mut commands: Commands,
    attempts: Query<&Attempts>,
) {
    for (entity, parent, id, target, origin, sent, base, mut reply) in &mut pending {
        let root = parent.parent();
        let current = roots
            .get(root)
            .ok()
            .and_then(|(_, session)| session)
            .is_some_and(|session| {
                session.connection == Some(sent.connection)
                    && session.origin == *origin
                    && session.binding_revision == sent.binding_revision
            });
        let value = reply.0.take();
        let mut retry = !current;
        if current {
            let Ok((path, _)) = roots.get(root) else {
                continue;
            };
            match value {
                Some(Ok(Response::Committed(receipt)))
                    if receipt.operation_id.to_string() == id.0
                        && receipt.entity_id == target.0
                        && base.0.and_then(|revision| revision.checked_add(1))
                            == Some(receipt.revision) =>
                {
                    commands.entity(entity).insert((
                        Acknowledge {
                            data: path.0.clone(),
                            origin: origin.clone(),
                            receipt,
                        },
                        PendingAcknowledge,
                    ));
                }
                Some(Ok(Response::Conflict { current })) => {
                    if let Ok(operation) = id.0.parse()
                        && current.as_ref().is_none_or(|record| {
                            record.id == target.0
                                && Option::<String>::try_from(super::RemoteProfileRecord(
                                    record,
                                    origin.account,
                                ))
                                .is_ok()
                        })
                    {
                        commands.entity(entity).insert((
                            Conflict(current.clone()),
                            SaveConflict {
                                data: path.0.clone(),
                                origin: origin.clone(),
                                operation,
                                current,
                            },
                            PendingSaveConflict,
                        ));
                    } else {
                        retry = true;
                    }
                }
                _ => retry = true,
            }
        }
        if retry {
            let count = Attempts(attempts.get(entity).map_or(0, |v| v.0.saturating_add(1)));
            let delay = Duration::from(&count);
            commands
                .entity(entity)
                .remove::<Busy>()
                .insert((count, Pause { duration: delay }));
        }
        commands
            .entity(entity)
            .remove::<Reply>()
            .remove::<Sending>();
    }
}

fn delay(
    pending: Populated<(Entity, &Pause), Without<Delayed>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for (target, pause) in &pending {
        let mut entity = commands.entity(target);
        entity.remove::<Pause>();
        if let Some(clock) = clock.as_deref() {
            entity.insert((
                Delayed,
                Deadline::<SyncPause>::from((clock, pause.duration)),
            ));
        }
    }
}

fn delay_discovery(
    pending: Populated<(Entity, &DiscoveryPause), Without<DiscoveryDelayed>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for (target, pause) in &pending {
        let mut entity = commands.entity(target);
        entity.remove::<DiscoveryPause>();
        if let Some(clock) = clock.as_deref() {
            entity.insert((
                DiscoveryDelayed,
                Deadline::<DiscoverySyncPause>::from((clock, pause.duration)),
            ));
        } else {
            entity.remove::<super::Enumerated>();
        }
    }
}

#[cfg(test)]
pub(super) fn run_seal_for_test(request: Seal) -> Result<Pending, String> {
    let mut app = App::new();
    app.add_plugins((
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        WorkerTaskPlugin::<SealOutcome>::default(),
    ))
    .add_systems(Update, submit_seal.in_set(JobSet::Submit));
    let entity = app
        .world_mut()
        .spawn((
            vmux_ecs::OperationBundle::try_new("account.profile-transfer").unwrap(),
            request,
        ))
        .id();
    Driver(&mut app)
        .drive_until(Duration::from_secs(5), |world| {
            world.get::<SealOutcome>(entity).is_some()
        })
        .expect("seal timed out");
    app.world_mut()
        .get_mut::<SealOutcome>(entity)
        .unwrap()
        .0
        .take()
        .unwrap()
}
