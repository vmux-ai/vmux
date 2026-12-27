use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_ecs::{
    IoTask, IoTaskPlugin, IoTaskSet, Shutdown, ShutdownBarrier, ShutdownComplete, ShutdownPlugin,
    ShutdownSet, TaskError,
};

pub use model::{
    DbError, DbExecuteCompleted, DbExecuteRequest, DbFailed, DbFtsHit, DbFtsSearchCompleted,
    DbFtsSearchRequest, DbLocation, DbMigrateRequest, DbMigration, DbMigrationCompleted,
    DbOperation, DbOperationKind, DbOutcome, DbParam, DbQueryCompleted, DbQueryRequest, DbRow,
    DbState, DbValue,
};

use model::{PendingExecute, PendingFtsSearch, PendingMigrate, PendingQuery};
use storage::{
    DbMemoryAnchor, SqliteConnection, SqliteExecutor, SqliteFts, SqliteMigrator, SqliteTarget,
};

mod model;
mod storage;

#[vmux_ecs::system_set]
pub enum DbSet {
    Prepare,
    Admit,
    Dispatch,
    Collect,
}

pub struct DbPlugin;

impl Plugin for DbPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            ShutdownPlugin,
            IoTaskPlugin::<DbMemoryAnchor, DbError>::default(),
            IoTaskPlugin::<DbOutcome, DbError>::default(),
        ))
        .add_message::<DbMigrateRequest>()
        .add_message::<DbExecuteRequest>()
        .add_message::<DbQueryRequest>()
        .add_message::<DbFtsSearchRequest>()
        .add_message::<DbMigrationCompleted>()
        .add_message::<DbExecuteCompleted>()
        .add_message::<DbQueryCompleted>()
        .add_message::<DbFtsSearchCompleted>()
        .add_message::<DbFailed>()
        .configure_sets(
            Update,
            (DbSet::Prepare, DbSet::Admit, DbSet::Dispatch)
                .chain()
                .before(IoTaskSet::all()),
        )
        .configure_sets(Update, DbSet::Collect.after(IoTaskSet::all()))
        .add_systems(Update, prepare_anchors.in_set(DbSet::Prepare))
        .add_systems(
            Update,
            (admit_migrate, admit_execute, admit_query, admit_fts_search)
                .chain()
                .in_set(DbSet::Admit),
        )
        .add_systems(
            Update,
            (
                dispatch_migrate,
                dispatch_execute,
                dispatch_query,
                dispatch_fts_search,
            )
                .chain()
                .in_set(DbSet::Dispatch),
        )
        .add_systems(Update, collect_outcomes.in_set(DbSet::Collect))
        .add_systems(Shutdown, begin_shutdown.in_set(ShutdownSet::Drain))
        .add_systems(
            ShutdownComplete,
            finish_shutdown.in_set(ShutdownSet::Complete),
        );
    }
}

#[derive(SystemParam)]
struct OutcomeWriters<'w> {
    migrated: MessageWriter<'w, DbMigrationCompleted>,
    executed: MessageWriter<'w, DbExecuteCompleted>,
    queried: MessageWriter<'w, DbQueryCompleted>,
    searched: MessageWriter<'w, DbFtsSearchCompleted>,
    failed: MessageWriter<'w, DbFailed>,
}

type AnchorlessMemory = (
    Without<DbMemoryAnchor>,
    Without<IoTask<DbMemoryAnchor, DbError>>,
    Without<TaskError<DbMemoryAnchor, DbError>>,
);

fn prepare_anchors(
    locations: Populated<(Entity, &DbLocation), AnchorlessMemory>,
    mut commands: Commands,
) {
    for (entity, location) in &locations {
        if matches!(location, DbLocation::Memory(_)) {
            let target = SqliteTarget::from(location);
            commands
                .entity(entity)
                .insert(IoTask::<DbMemoryAnchor, DbError>::spawn(async move {
                    SqliteConnection(target).open_memory_anchor()
                }));
        }
    }
}

fn admit_migrate(
    mut requests: PopulatedMessageReader<DbMigrateRequest>,
    locations: Query<&DbLocation>,
    mut failed: MessageWriter<DbFailed>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if locations.get(request.db).is_err() {
            failed.write(DbFailed {
                db: request.db,
                tag: "migrate".to_string(),
                error: DbError::DbNotFound(request.db),
            });
            continue;
        }
        commands.spawn((
            ChildOf(request.db),
            DbOperation {
                tag: "migrate".to_string(),
                kind: DbOperationKind::Migrate,
            },
            PendingMigrate {
                migrations: request.migrations.clone(),
            },
        ));
    }
}

fn admit_execute(
    mut requests: PopulatedMessageReader<DbExecuteRequest>,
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
                kind: DbOperationKind::Execute,
            },
            PendingExecute {
                sql: request.sql.clone(),
                params: request.params.clone(),
            },
        ));
    }
}

fn admit_query(
    mut requests: PopulatedMessageReader<DbQueryRequest>,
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
                kind: DbOperationKind::Query,
            },
            PendingQuery {
                sql: request.sql.clone(),
                params: request.params.clone(),
            },
        ));
    }
}

fn admit_fts_search(
    mut requests: PopulatedMessageReader<DbFtsSearchRequest>,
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
                kind: DbOperationKind::FtsSearch,
            },
            PendingFtsSearch {
                table: request.table.clone(),
                query: request.query.clone(),
                limit: request.limit,
            },
        ));
    }
}

type LocationAnchorQuery<'a> = (
    &'a DbLocation,
    Option<&'a DbMemoryAnchor>,
    Option<&'a TaskError<DbMemoryAnchor, DbError>>,
);

fn dispatch_migrate(
    pending: Populated<(Entity, &ChildOf, &DbOperation, &PendingMigrate)>,
    dbs: Query<LocationAnchorQuery<'_>>,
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
        let migrations = work.migrations.clone();
        commands.entity(entity).remove::<PendingMigrate>().insert(
            IoTask::<DbOutcome, DbError>::spawn(
                async move { SqliteMigrator(target).run(migrations) },
            ),
        );
    }
}

fn dispatch_execute(
    pending: Populated<(Entity, &ChildOf, &DbOperation, &PendingExecute)>,
    dbs: Query<LocationAnchorQuery<'_>>,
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
        let sql = work.sql.clone();
        let params = work.params.clone();
        commands.entity(entity).remove::<PendingExecute>().insert(
            IoTask::<DbOutcome, DbError>::spawn(async move {
                SqliteExecutor(target).execute(&sql, &params)
            }),
        );
    }
}

fn dispatch_query(
    pending: Populated<(Entity, &ChildOf, &DbOperation, &PendingQuery)>,
    dbs: Query<LocationAnchorQuery<'_>>,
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
        let sql = work.sql.clone();
        let params = work.params.clone();
        commands.entity(entity).remove::<PendingQuery>().insert(
            IoTask::<DbOutcome, DbError>::spawn(async move {
                SqliteExecutor(target).query(&sql, &params)
            }),
        );
    }
}

fn dispatch_fts_search(
    pending: Populated<(Entity, &ChildOf, &DbOperation, &PendingFtsSearch)>,
    dbs: Query<LocationAnchorQuery<'_>>,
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
        let table = work.table.clone();
        let query = work.query.clone();
        let limit = work.limit;
        commands.entity(entity).remove::<PendingFtsSearch>().insert(
            IoTask::<DbOutcome, DbError>::spawn(async move {
                SqliteFts(target).search(&table, &query, limit)
            }),
        );
    }
}

type CompletedOpQuery<'a> = (
    Entity,
    &'a ChildOf,
    &'a DbOperation,
    Option<&'a DbOutcome>,
    Option<&'a TaskError<DbOutcome, DbError>>,
);

type CompletedOpFilter = Or<(Added<DbOutcome>, Added<TaskError<DbOutcome, DbError>>)>;

fn collect_outcomes(
    completed: Populated<CompletedOpQuery<'_>, CompletedOpFilter>,
    mut states: Query<&mut DbState>,
    mut writers: OutcomeWriters,
    mut commands: Commands,
) {
    for (entity, parent, op, outcome, task_error) in &completed {
        let db = parent.parent();
        if let Some(outcome) = outcome {
            match outcome {
                DbOutcome::Migrated {
                    version,
                    applied,
                    wal_enabled,
                } => {
                    if let Ok(mut state) = states.get_mut(db) {
                        state.schema_version = *version;
                        state.wal_enabled = *wal_enabled;
                        state.ready = true;
                    }
                    writers.migrated.write(DbMigrationCompleted {
                        db,
                        version: *version,
                        applied: *applied,
                    });
                }
                DbOutcome::Executed {
                    rows_affected,
                    wal_enabled,
                } => {
                    if let Ok(mut state) = states.get_mut(db) {
                        state.wal_enabled = *wal_enabled;
                        state.ready = true;
                    }
                    writers.executed.write(DbExecuteCompleted {
                        db,
                        tag: op.tag.clone(),
                        rows_affected: *rows_affected,
                    });
                }
                DbOutcome::Queried { rows, wal_enabled } => {
                    if let Ok(mut state) = states.get_mut(db) {
                        state.wal_enabled = *wal_enabled;
                        state.ready = true;
                    }
                    writers.queried.write(DbQueryCompleted {
                        db,
                        tag: op.tag.clone(),
                        rows: rows.clone(),
                    });
                }
                DbOutcome::FtsSearched { hits, wal_enabled } => {
                    if let Ok(mut state) = states.get_mut(db) {
                        state.wal_enabled = *wal_enabled;
                        state.ready = true;
                    }
                    writers.searched.write(DbFtsSearchCompleted {
                        db,
                        tag: op.tag.clone(),
                        hits: hits.clone(),
                    });
                }
                DbOutcome::Checkpointed => {
                    commands.entity(db).try_remove::<ShutdownBarrier>();
                }
            }
        } else if let Some(task_error) = task_error {
            let error = task_error
                .error()
                .cloned()
                .unwrap_or_else(|| DbError::Sqlite(task_error.to_string()));
            if op.kind == DbOperationKind::Checkpoint {
                tracing::warn!(?db, %error, "WAL checkpoint failed during shutdown");
                commands.entity(db).try_remove::<ShutdownBarrier>();
            } else {
                writers.failed.write(DbFailed {
                    db,
                    tag: op.tag.clone(),
                    error,
                });
            }
        }
        commands.entity(entity).try_despawn();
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
