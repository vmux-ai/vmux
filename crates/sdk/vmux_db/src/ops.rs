use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{IoTask, Shutdown, ShutdownBarrier, ShutdownComplete, ShutdownSet, TaskError};

use crate::DbSet;
use crate::model::{
    BackupCompleted, BackupRequest, DbError, DbFailed, DbLocation, DbOperation, DbOperationKind,
    DbOutcome, DbState, PendingBackup, PendingTransaction, TransactionCompleted,
    TransactionRequest,
};
use crate::storage::{
    DbMemoryAnchor, SqliteBackup, SqliteConnection, SqliteTarget, SqliteTransaction,
};

#[vmux_ecs::system_set]
pub(super) enum DbStageSet {
    CoreAdmit,
    ExtendedAdmit,
    CoreDispatch,
    ExtendedDispatch,
    CoreCollect,
    ExtendedCollect,
}

pub(super) struct OpsPlugin;

impl Plugin for OpsPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<TransactionRequest>()
            .add_message::<BackupRequest>()
            .add_message::<TransactionCompleted>()
            .add_message::<BackupCompleted>()
            .configure_sets(
                Update,
                (DbStageSet::CoreAdmit, DbStageSet::ExtendedAdmit)
                    .chain()
                    .in_set(DbSet::Admit),
            )
            .configure_sets(
                Update,
                (DbStageSet::CoreDispatch, DbStageSet::ExtendedDispatch)
                    .chain()
                    .in_set(DbSet::Dispatch),
            )
            .configure_sets(
                Update,
                (DbStageSet::CoreCollect, DbStageSet::ExtendedCollect)
                    .chain()
                    .in_set(DbSet::Collect),
            )
            .add_systems(
                Update,
                (admit_transaction, admit_backup)
                    .chain()
                    .in_set(DbStageSet::ExtendedAdmit),
            )
            .add_systems(
                Update,
                (start_transaction, start_backup)
                    .chain()
                    .in_set(DbStageSet::ExtendedDispatch),
            )
            .add_systems(Update, collect_outcomes.in_set(DbStageSet::ExtendedCollect))
            .add_systems(Shutdown, begin_shutdown.in_set(ShutdownSet::Drain))
            .add_systems(
                ShutdownComplete,
                finish_shutdown.in_set(ShutdownSet::Complete),
            );
    }
}

fn admit_transaction(
    mut requests: PopulatedMessageReader<TransactionRequest>,
    locations: Query<&DbLocation>,
    mut failed: MessageWriter<DbFailed>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if locations.get(request.db).is_err() {
            failed.write(DbFailed {
                db: request.db,
                tag: request.tag.clone(),
                error: DbError::DbNotFound(request.db),
            });
            continue;
        }
        commands.spawn((
            ChildOf(request.db),
            DbOperation {
                tag: request.tag.clone(),
                kind: DbOperationKind::Transaction,
            },
            PendingTransaction {
                statements: request.statements.clone(),
            },
        ));
    }
}

fn admit_backup(
    mut requests: PopulatedMessageReader<BackupRequest>,
    locations: Query<&DbLocation>,
    mut failed: MessageWriter<DbFailed>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if locations.get(request.db).is_err() {
            failed.write(DbFailed {
                db: request.db,
                tag: request.tag.clone(),
                error: DbError::DbNotFound(request.db),
            });
            continue;
        }
        commands.spawn((
            ChildOf(request.db),
            DbOperation {
                tag: request.tag.clone(),
                kind: DbOperationKind::Backup,
            },
            PendingBackup {
                destination: request.destination.clone(),
            },
        ));
    }
}

fn start_transaction(
    pending: Populated<(Entity, &ChildOf, &DbOperation, &PendingTransaction)>,
    dbs: Query<(
        &DbLocation,
        Option<&DbMemoryAnchor>,
        Option<&TaskError<DbMemoryAnchor, DbError>>,
    )>,
    mut failed: MessageWriter<DbFailed>,
    mut commands: Commands,
) {
    for (entity, parent, op, work) in &pending {
        let db = parent.parent();
        let Ok((location, anchor, anchor_error)) = dbs.get(db) else {
            commands.entity(entity).try_despawn();
            continue;
        };
        if matches!(location, DbLocation::Memory(_)) && anchor.is_none() {
            if let Some(error) = anchor_error {
                let err = error
                    .error()
                    .cloned()
                    .unwrap_or_else(|| DbError::Sqlite(error.to_string()));
                failed.write(DbFailed {
                    db,
                    tag: op.tag.clone(),
                    error: err,
                });
                commands.entity(entity).try_despawn();
            }
            continue;
        }
        let target = SqliteTarget::from(location);
        let statements = work.statements.clone();
        commands
            .entity(entity)
            .remove::<PendingTransaction>()
            .insert(IoTask::<DbOutcome, DbError>::spawn(async move {
                DbOutcome::try_from(SqliteTransaction { target, statements })
            }));
    }
}

fn start_backup(
    pending: Populated<(Entity, &ChildOf, &DbOperation, &PendingBackup)>,
    dbs: Query<(
        &DbLocation,
        Option<&DbMemoryAnchor>,
        Option<&TaskError<DbMemoryAnchor, DbError>>,
    )>,
    mut failed: MessageWriter<DbFailed>,
    mut commands: Commands,
) {
    for (entity, parent, op, work) in &pending {
        let db = parent.parent();
        let Ok((location, anchor, anchor_error)) = dbs.get(db) else {
            commands.entity(entity).try_despawn();
            continue;
        };
        if matches!(location, DbLocation::Memory(_)) && anchor.is_none() {
            if let Some(error) = anchor_error {
                let err = error
                    .error()
                    .cloned()
                    .unwrap_or_else(|| DbError::Sqlite(error.to_string()));
                failed.write(DbFailed {
                    db,
                    tag: op.tag.clone(),
                    error: err,
                });
                commands.entity(entity).try_despawn();
            }
            continue;
        }
        let target = SqliteTarget::from(location);
        let destination = work.destination.clone();
        commands.entity(entity).remove::<PendingBackup>().insert(
            IoTask::<DbOutcome, DbError>::spawn(async move {
                DbOutcome::try_from(SqliteBackup {
                    target,
                    destination,
                })
            }),
        );
    }
}

fn collect_outcomes(
    completed: Populated<(Entity, &ChildOf, &DbOperation, &DbOutcome), Added<DbOutcome>>,
    mut states: Query<&mut DbState>,
    mut transacted: MessageWriter<TransactionCompleted>,
    mut backed_up: MessageWriter<BackupCompleted>,
    mut commands: Commands,
) {
    for (entity, parent, op, outcome) in &completed {
        let db = parent.parent();
        match outcome {
            DbOutcome::Transaction {
                total_rows_affected,
                wal_enabled,
            } => {
                if let Ok(mut state) = states.get_mut(db) {
                    state.wal_enabled = *wal_enabled;
                    state.ready = true;
                }
                transacted.write(TransactionCompleted {
                    db,
                    tag: op.tag.clone(),
                    total_rows_affected: *total_rows_affected,
                });
                commands.entity(entity).try_despawn();
            }
            DbOutcome::Backup {
                destination,
                byte_len,
                wal_enabled,
            } => {
                if let Ok(mut state) = states.get_mut(db) {
                    state.wal_enabled = *wal_enabled;
                    state.ready = true;
                }
                backed_up.write(BackupCompleted {
                    db,
                    tag: op.tag.clone(),
                    destination: destination.clone(),
                    byte_len: *byte_len,
                });
                commands.entity(entity).try_despawn();
            }
            DbOutcome::Migrated { .. }
            | DbOutcome::Executed { .. }
            | DbOutcome::Queried { .. }
            | DbOutcome::FtsSearched { .. }
            | DbOutcome::Checkpointed => {}
        }
    }
}

fn begin_shutdown(dbs: Query<(Entity, &DbLocation)>, mut commands: Commands) {
    for (entity, location) in &dbs {
        if matches!(location, DbLocation::File(_)) {
            let target = SqliteTarget::from(location);
            commands.entity(entity).insert(ShutdownBarrier);
            commands.spawn((
                ChildOf(entity),
                DbOperation {
                    tag: "wal_checkpoint".to_string(),
                    kind: DbOperationKind::Checkpoint,
                },
                IoTask::<DbOutcome, DbError>::spawn(async move {
                    SqliteConnection(target).checkpoint()
                }),
            ));
        }
    }
}

fn finish_shutdown(
    ops: Query<Entity, With<DbOperation>>,
    dbs: Query<Entity, With<DbLocation>>,
    mut commands: Commands,
) {
    for entity in &ops {
        commands.entity(entity).try_despawn();
    }
    for entity in &dbs {
        commands
            .entity(entity)
            .try_remove::<(ShutdownBarrier, DbMemoryAnchor)>();
    }
}
