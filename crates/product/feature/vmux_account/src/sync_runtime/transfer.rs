use std::marker::PhantomData;
use std::path::PathBuf;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use rusqlite::{Connection, TransactionBehavior, params};
use uuid::Uuid;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{JobWake, Operation, OperationState, Uuid as Id};
use vmux_job::{
    BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, BlockingTaskRunning, JobSet, Lane,
};

use super::settlement::{Acknowledge, PendingAcknowledge, PendingSaveConflict, SaveConflict};
use super::store::{SyncDb, SyncTx};
use super::{
    Attempts, BaseRevision, Busy, Conflict, Context, Delayed, DiscoveryDelayed, DiscoveryPause,
    DiscoverySyncPause, Outbound, Pause, Refresh, SentOn, SyncPause, SyncPhase, TaskOwner,
    TaskResultFilter,
};
use crate::cloud::transport::Reply;
use crate::mutations::Target;
use crate::sync::{Origin, Pending, UploadRequest};
use crate::wire::{ProfileChange, Response};
use crate::{Location, Root};

pub(super) struct TransferPlugin;

impl bevy_app::Plugin for TransferPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<SyncPause>::default(),
            DeadlinePlugin::<DiscoverySyncPause>::default(),
            BlockingTaskPlugin::<SealOutcome>::default(),
        ))
        .add_observer(wake::<Seal>)
        .add_systems(
            Update,
            submit_seal
                .in_set(JobSet::Submit)
                .run_if(any_with_component::<Seal>),
        )
        .add_systems(
            Update,
            (
                seal.run_if(any_with_component::<Outbound>),
                receive_seal.run_if(
                    any_with_component::<SealOutcome>
                        .or_else(any_with_component::<BlockingTaskFailed<SealOutcome>>),
                ),
                receive_upload
                    .run_if(any_with_component::<Sending>)
                    .run_if(any_with_component::<Reply>),
                delay.run_if(any_with_component::<Pause>),
                delay_discovery.run_if(any_with_component::<DiscoveryPause>),
            )
                .chain()
                .in_set(SyncPhase::Transfer),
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
    pending: Query<
        (Entity, &Seal, Option<&ChildOf>, &OperationState),
        (With<Operation>, Without<BlockingTaskRunning<SealOutcome>>),
    >,
    mut submit: BlockingSubmit,
    mut commands: Commands,
) {
    for (entity, job, parent, state) in &pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).try_remove::<Seal>();
            continue;
        }
        let job = job.clone();
        if submit.spawn(entity, Lane::Short, move || {
            let result = (|| -> Result<Pending, String> {
                let mut db = SyncDb(
                    Connection::open(job.data.join("accounts.sqlite"))
                        .map_err(|error| error.to_string())?,
                );
                db.ensure_schema()?;
                let transaction =
                    db.0.transaction_with_behavior(TransactionBehavior::Immediate)
                        .map_err(|error| error.to_string())?;
                let tx = SyncTx(&transaction);
                let mut pending = tx
                    .entry(&job.origin, job.operation)?
                    .ok_or("outbound operation disappeared")?;
                if pending.base_revision.is_none() {
                    if tx
                        .state(&job.origin, pending.profile_id)?
                        .map_or(0, |state| state.remote_revision)
                        != job.revision
                    {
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
        }) {
            commands.entity(entity).try_remove::<Seal>().try_insert((
                OperationState::Running,
                TaskOwner::<SealOutcome>(parent.map(ChildOf::parent), PhantomData),
            ));
        }
    }
}

fn wake<T: Component>(_input: On<Add<T>>, wake: Option<Res<JobWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

fn seal(
    pending: Query<
        '_,
        '_,
        (
            Entity,
            &'static ChildOf,
            &'static Id,
            &'static Target,
            &'static Origin,
            &'static vmux_ecs::Order,
        ),
        (
            With<Outbound>,
            Without<Busy>,
            Without<Conflict>,
            Without<Delayed>,
        ),
    >,
    busy: Query<'_, '_, (&'static ChildOf, &'static Origin), (With<Outbound>, With<Busy>)>,
    context: Context,
    roots: Query<&Location, With<Root>>,
    mut commands: Commands,
    conflicts: Query<
        '_,
        '_,
        (&'static ChildOf, &'static Target, &'static Origin),
        (With<Outbound>, With<Conflict>),
    >,
) {
    let mut ordered: Vec<_> = pending.iter().collect();
    ordered.sort_by_key(|item| item.5.0);
    let mut active = std::collections::HashSet::new();
    for (owner, origin) in &busy {
        if context
            .origin(owner.parent())
            .is_some_and(|(current, _)| current == *origin)
        {
            active.insert(owner.parent());
        }
    }
    for (entity, parent, id, target, origin, _) in ordered {
        let root = parent.parent();
        if active.contains(&root) {
            continue;
        }
        let Some((connection, current, binding_revision)) = context.connection(root) else {
            continue;
        };
        if current != *origin {
            continue;
        }
        if conflicts.iter().any(|(parent, conflicting, current)| {
            parent.parent() == root && conflicting.0 == target.0 && *current == *origin
        }) {
            continue;
        }
        let Some((_, revision)) = context.profile(root, target.0, origin) else {
            continue;
        };
        let Ok(path) = roots.get(root) else {
            continue;
        };
        let Ok(operation) = id.0.parse() else {
            continue;
        };
        commands.entity(entity).insert((
            Busy,
            SentOn {
                connection,
                binding_revision,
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
    mut results: Query<
        (
            Entity,
            Option<&mut SealOutcome>,
            Option<&BlockingTaskFailed<SealOutcome>>,
            &TaskOwner<SealOutcome>,
            Option<&ChildOf>,
        ),
        TaskResultFilter<SealOutcome>,
    >,
    context: Context,
    sent: Query<(&ChildOf, &SentOn, &Origin)>,
    mut requests: MessageWriter<UploadRequest>,
    mut commands: Commands,
    attempts: Query<&Attempts>,
    wake: Option<Res<JobWake>>,
) {
    for (entity, outcome, failed, owner, parent) in &mut results {
        commands.entity(entity).remove::<(
            SealOutcome,
            BlockingTaskFailed<SealOutcome>,
            TaskOwner<SealOutcome>,
            Seal,
        )>();
        if owner.0 != parent.map(ChildOf::parent) {
            continue;
        }
        let value = match (outcome, failed) {
            (Some(mut outcome), _) => outcome.0.take().unwrap_or_else(|| Err("consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let Ok((parent, sent, origin)) = sent.get(entity) else {
            continue;
        };
        if let Ok(entry) = value {
            if let Some(base_revision) = entry.base_revision
                && context.connection(parent.parent()).is_some_and(
                    |(connection, current, revision)| {
                        connection == sent.connection
                            && current == *origin
                            && revision == sent.binding_revision
                            && context
                                .profile(parent.parent(), entry.profile_id, origin)
                                .is_some()
                    },
                )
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
            } else {
                let count = Attempts(
                    attempts
                        .get(entity)
                        .map_or(0, |value| value.0.saturating_add(1)),
                );
                let delay = Duration::from(&count);
                commands
                    .entity(entity)
                    .remove::<Busy>()
                    .insert((count, Pause { duration: delay }));
                commands.entity(parent.parent()).insert(Refresh);
            }
        } else {
            let count = Attempts(
                attempts
                    .get(entity)
                    .map_or(0, |value| value.0.saturating_add(1)),
            );
            let delay = Duration::from(&count);
            commands
                .entity(entity)
                .remove::<Busy>()
                .insert((count, Pause { duration: delay }));
            commands.entity(parent.parent()).insert(Refresh);
        }
    }
}

fn receive_upload(
    mut pending: Query<
        '_,
        '_,
        (
            Entity,
            &'static ChildOf,
            &'static Id,
            &'static Target,
            &'static Origin,
            &'static SentOn,
            &'static BaseRevision,
            &'static mut Reply,
        ),
        With<Sending>,
    >,
    context: Context,
    roots: Query<&Location, With<Root>>,
    mut commands: Commands,
    attempts: Query<&Attempts>,
) {
    for (entity, parent, id, target, origin, sent, base, mut reply) in &mut pending {
        let root = parent.parent();
        let current = context
            .connection(root)
            .is_some_and(|(connection, current, revision)| {
                connection == sent.connection
                    && current == *origin
                    && revision == sent.binding_revision
            });
        let value = reply.0.take();
        let mut retry = !current;
        if current {
            let Ok(path) = roots.get(root) else {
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
                                && super::RemoteProfileRecord(record)
                                    .name(origin.account)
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
    pending: Query<(Entity, &Pause), Without<Delayed>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for (target, pause) in &pending {
        let mut entity = commands.entity(target);
        entity.remove::<Pause>();
        if let Some(clock) = clock.as_deref() {
            entity.insert((Delayed, Deadline::<SyncPause>::after(clock, pause.duration)));
        }
    }
}

fn delay_discovery(
    pending: Query<(Entity, &DiscoveryPause), Without<DiscoveryDelayed>>,
    clock: Option<Res<Clock>>,
    mut commands: Commands,
) {
    for (target, pause) in &pending {
        let mut entity = commands.entity(target);
        entity.remove::<DiscoveryPause>();
        if let Some(clock) = clock.as_deref() {
            entity.insert((
                DiscoveryDelayed,
                Deadline::<DiscoverySyncPause>::after(clock, pause.duration),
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
        BlockingTaskPlugin::<SealOutcome>::default(),
    ))
    .add_systems(Update, submit_seal.in_set(JobSet::Submit));
    let entity = app
        .world_mut()
        .spawn((
            Operation::bundle("account.profile-transfer").unwrap(),
            request,
        ))
        .id();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        if let Some(mut outcome) = app.world_mut().get_mut::<SealOutcome>(entity) {
            return outcome.0.take().unwrap();
        }
        assert!(std::time::Instant::now() < deadline, "seal timed out");
        std::thread::sleep(Duration::from_millis(1));
    }
}
