use std::path::PathBuf;
use std::time::Duration;

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use rusqlite::{Connection, TransactionBehavior, params};
use uuid::Uuid;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{JobWake, Uuid as Id};
use vmux_job::{Job, JobPlugin, JobRequest, JobResult};

use super::settlement::{Acknowledge, SaveConflict};
use super::store::{SyncDb, SyncTx};
use super::{
    Attempts, BaseRevision, Busy, Conflict, Context, Delayed, DiscoveryDelayed, DiscoveryPause,
    DiscoverySyncPause, Outbound, Pause, Refresh, Results, SentOn, SyncPause, SyncPhase,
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
            JobPlugin::<Seal>::default(),
        ))
        .add_observer(wake::<Seal>)
        .add_systems(
            Update,
            (
                seal.run_if(any_with_component::<Outbound>),
                receive_seal.run_if(any_with_component::<JobResult<Seal>>),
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

#[derive(Clone)]
pub(super) struct Seal {
    pub(super) data: PathBuf,
    pub(super) origin: Origin,
    pub(super) operation: Uuid,
    pub(super) revision: u64,
}

impl Job for Seal {
    type Output = Result<Pending, String>;

    fn run(self) -> Self::Output {
        let mut db = SyncDb(
            Connection::open(self.data.join("accounts.sqlite"))
                .map_err(|error| error.to_string())?,
        );
        db.ensure_schema()?;
        let transaction =
            db.0.transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|error| error.to_string())?;
        let tx = SyncTx(&transaction);
        let mut pending = tx
            .entry(&self.origin, self.operation)?
            .ok_or("outbound operation disappeared")?;
        if pending.base_revision.is_none() {
            if tx
                .state(&self.origin, pending.profile_id)?
                .map_or(0, |state| state.remote_revision)
                != self.revision
            {
                return Err("Profile checkpoint changed before dispatch".into());
            }
            pending.base_revision = Some(self.revision);
            let value = serde_json::to_string(&pending).map_err(|error| error.to_string())?;
            transaction
                .execute(
                    "update profile_outbox set value=?2 where id=?1",
                    params![pending.operation_id.to_string(), value],
                )
                .map_err(|error| error.to_string())?;
        }
        transaction.commit().map_err(|error| error.to_string())?;
        Ok(pending)
    }
}

fn wake<J: Job>(_input: On<Add<JobRequest<J>>>, wake: Option<Res<JobWake>>) {
    if let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

type BusyOwners<'w, 's> =
    Query<'w, 's, (&'static ChildOf, &'static Origin), (With<Outbound>, With<Busy>)>;

type ConflictOwners<'w, 's> = Query<
    'w,
    's,
    (&'static ChildOf, &'static Target, &'static Origin),
    (With<Outbound>, With<Conflict>),
>;

type SealPending<'w, 's> = Query<
    'w,
    's,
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
>;

type ReceiveUploadPending<'w, 's> = Query<
    'w,
    's,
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
>;

fn seal(
    pending: SealPending<'_, '_>,
    busy: BusyOwners<'_, '_>,
    context: Context,
    roots: Query<&Location, With<Root>>,
    mut commands: Commands,
    conflicts: ConflictOwners<'_, '_>,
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
            JobRequest(Seal {
                data: path.0.clone(),
                origin: origin.clone(),
                operation,
                revision,
            }),
        ));
        active.insert(root);
    }
}

fn receive_seal(
    mut results: Results<Seal>,
    context: Context,
    sent: Query<(&ChildOf, &SentOn, &Origin)>,
    mut requests: MessageWriter<UploadRequest>,
    mut commands: Commands,
    attempts: Query<&Attempts>,
    wake: Option<Res<JobWake>>,
) {
    for (entity, mut result, owner, parent) in &mut results {
        if !vmux_job::JobOwnership::accepts(owner, parent) {
            continue;
        }
        let value = std::mem::replace(&mut result.0, Err("consumed".into()));
        let Ok((parent, sent, origin)) = sent.get(entity) else {
            continue;
        };
        if let Ok(Ok(entry)) = value {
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
        commands
            .entity(entity)
            .remove::<JobResult<Seal>>()
            .remove::<JobRequest<Seal>>();
    }
}

fn receive_upload(
    mut pending: ReceiveUploadPending<'_, '_>,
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
                    let request = Acknowledge {
                        data: path.0.clone(),
                        origin: origin.clone(),
                        receipt,
                    };
                    commands
                        .entity(entity)
                        .insert((request.clone(), JobRequest(request)));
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
                        let request = SaveConflict {
                            data: path.0.clone(),
                            origin: origin.clone(),
                            operation,
                            current: current.clone(),
                        };
                        commands.entity(entity).insert((
                            Conflict(current.clone()),
                            request.clone(),
                            JobRequest(request),
                        ));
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
                    }
                }
                _ => {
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
                }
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
