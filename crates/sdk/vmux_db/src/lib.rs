use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{
    AsyncIoTask, AsyncIoTaskPlugin, AsyncIoTaskSet, ShutdownBarrier, ShutdownPlugin, TaskError,
};

pub use model::{
    BackupCompleted, BackupRequest, DbError, ExecuteCompleted, ExecuteRequest, Failed, FtsHit,
    FtsSearchCompleted, FtsSearchRequest, Location, MigrateRequest, Migration, MigrationCompleted,
    Operation, OperationKind, Outcome, Param, QueryCompleted, QueryRequest, Row, State, Statement,
    TransactionCompleted, TransactionRequest, Value,
};

use model::{PendingExecute, PendingFtsSearch, PendingMigrate, PendingQuery};
use ops::{DbStageSet, OpsPlugin};
use storage::{
    DbMemoryAnchor, SqliteConnection, SqliteExecute, SqliteFts, SqliteMigrator, SqliteQuery,
    SqliteTarget,
};

mod model;
mod ops;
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
            AsyncIoTaskPlugin::<DbMemoryAnchor, DbError>::default(),
            AsyncIoTaskPlugin::<Outcome, DbError>::default(),
            OpsPlugin,
        ))
        .add_message::<MigrateRequest>()
        .add_message::<ExecuteRequest>()
        .add_message::<QueryRequest>()
        .add_message::<FtsSearchRequest>()
        .add_message::<MigrationCompleted>()
        .add_message::<ExecuteCompleted>()
        .add_message::<QueryCompleted>()
        .add_message::<FtsSearchCompleted>()
        .add_message::<Failed>()
        .configure_sets(
            Update,
            (DbSet::Prepare, DbSet::Admit, DbSet::Dispatch)
                .chain()
                .before(AsyncIoTaskSet::all()),
        )
        .configure_sets(Update, DbSet::Collect.after(AsyncIoTaskSet::all()))
        .add_systems(Update, prepare_anchors.in_set(DbSet::Prepare))
        .add_systems(
            Update,
            (admit_migrate, admit_execute, admit_query, admit_fts_search)
                .chain()
                .in_set(DbStageSet::CoreAdmit),
        )
        .add_systems(
            Update,
            (start_migrate, start_execute, start_query, start_fts_search)
                .chain()
                .in_set(DbStageSet::CoreDispatch),
        )
        .add_systems(Update, collect_outcomes.in_set(DbStageSet::CoreCollect));
    }
}

fn prepare_anchors(
    locations: Populated<
        (Entity, &Location),
        (
            Without<DbMemoryAnchor>,
            Without<AsyncIoTask<DbMemoryAnchor, DbError>>,
            Without<TaskError<DbMemoryAnchor, DbError>>,
        ),
    >,
    mut commands: Commands,
) {
    for (entity, location) in &locations {
        if matches!(location, Location::Memory(_)) {
            let target = SqliteTarget::from(location);
            commands
                .entity(entity)
                .insert(AsyncIoTask::<DbMemoryAnchor, DbError>::spawn(async move {
                    DbMemoryAnchor::try_from(SqliteConnection(target))
                }));
        }
    }
}

fn admit_migrate(
    mut requests: PopulatedMessageReader<MigrateRequest>,
    locations: Query<&Location>,
    mut failed: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if locations.get(request.db).is_err() {
            failed.write(Failed {
                db: request.db,
                tag: "migrate".to_string(),
                error: DbError::DbNotFound(request.db),
            });
            continue;
        }
        commands.spawn((
            ChildOf(request.db),
            Operation {
                tag: "migrate".to_string(),
                kind: OperationKind::Migrate,
            },
            PendingMigrate {
                migrations: request.migrations.clone(),
            },
        ));
    }
}

fn admit_execute(
    mut requests: PopulatedMessageReader<ExecuteRequest>,
    locations: Query<&Location>,
    mut failed: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if locations.get(request.db).is_err() {
            failed.write(Failed {
                db: request.db,
                tag: request.tag.clone(),
                error: DbError::DbNotFound(request.db),
            });
            continue;
        }
        commands.spawn((
            ChildOf(request.db),
            Operation {
                tag: request.tag.clone(),
                kind: OperationKind::Execute,
            },
            PendingExecute {
                sql: request.sql.clone(),
                params: request.params.clone(),
            },
        ));
    }
}

fn admit_query(
    mut requests: PopulatedMessageReader<QueryRequest>,
    locations: Query<&Location>,
    mut failed: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if locations.get(request.db).is_err() {
            failed.write(Failed {
                db: request.db,
                tag: request.tag.clone(),
                error: DbError::DbNotFound(request.db),
            });
            continue;
        }
        commands.spawn((
            ChildOf(request.db),
            Operation {
                tag: request.tag.clone(),
                kind: OperationKind::Query,
            },
            PendingQuery {
                sql: request.sql.clone(),
                params: request.params.clone(),
            },
        ));
    }
}

fn admit_fts_search(
    mut requests: PopulatedMessageReader<FtsSearchRequest>,
    locations: Query<&Location>,
    mut failed: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if locations.get(request.db).is_err() {
            failed.write(Failed {
                db: request.db,
                tag: request.tag.clone(),
                error: DbError::DbNotFound(request.db),
            });
            continue;
        }
        commands.spawn((
            ChildOf(request.db),
            Operation {
                tag: request.tag.clone(),
                kind: OperationKind::FtsSearch,
            },
            PendingFtsSearch {
                table: request.table.clone(),
                query: request.query.clone(),
                limit: request.limit,
            },
        ));
    }
}

fn start_migrate(
    pending: Populated<(Entity, &ChildOf, &Operation, &PendingMigrate)>,
    dbs: Query<(
        &Location,
        Option<&DbMemoryAnchor>,
        Option<&TaskError<DbMemoryAnchor, DbError>>,
    )>,
    mut failed: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for (entity, parent, op, work) in &pending {
        let db = parent.parent();
        let Ok((location, anchor, anchor_error)) = dbs.get(db) else {
            commands.entity(entity).try_despawn();
            continue;
        };
        if matches!(location, Location::Memory(_)) && anchor.is_none() {
            if let Some(error) = anchor_error {
                let err = error
                    .error()
                    .cloned()
                    .unwrap_or_else(|| DbError::Sqlite(error.to_string()));
                failed.write(Failed {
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
            AsyncIoTask::<Outcome, DbError>::spawn(async move {
                Outcome::try_from(SqliteMigrator { target, migrations })
            }),
        );
    }
}

fn start_execute(
    pending: Populated<(Entity, &ChildOf, &Operation, &PendingExecute)>,
    dbs: Query<(
        &Location,
        Option<&DbMemoryAnchor>,
        Option<&TaskError<DbMemoryAnchor, DbError>>,
    )>,
    mut failed: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for (entity, parent, op, work) in &pending {
        let db = parent.parent();
        let Ok((location, anchor, anchor_error)) = dbs.get(db) else {
            commands.entity(entity).try_despawn();
            continue;
        };
        if matches!(location, Location::Memory(_)) && anchor.is_none() {
            if let Some(error) = anchor_error {
                let err = error
                    .error()
                    .cloned()
                    .unwrap_or_else(|| DbError::Sqlite(error.to_string()));
                failed.write(Failed {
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
            AsyncIoTask::<Outcome, DbError>::spawn(async move {
                Outcome::try_from(SqliteExecute {
                    target,
                    sql,
                    params,
                })
            }),
        );
    }
}

fn start_query(
    pending: Populated<(Entity, &ChildOf, &Operation, &PendingQuery)>,
    dbs: Query<(
        &Location,
        Option<&DbMemoryAnchor>,
        Option<&TaskError<DbMemoryAnchor, DbError>>,
    )>,
    mut failed: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for (entity, parent, op, work) in &pending {
        let db = parent.parent();
        let Ok((location, anchor, anchor_error)) = dbs.get(db) else {
            commands.entity(entity).try_despawn();
            continue;
        };
        if matches!(location, Location::Memory(_)) && anchor.is_none() {
            if let Some(error) = anchor_error {
                let err = error
                    .error()
                    .cloned()
                    .unwrap_or_else(|| DbError::Sqlite(error.to_string()));
                failed.write(Failed {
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
            AsyncIoTask::<Outcome, DbError>::spawn(async move {
                Outcome::try_from(SqliteQuery {
                    target,
                    sql,
                    params,
                })
            }),
        );
    }
}

fn start_fts_search(
    pending: Populated<(Entity, &ChildOf, &Operation, &PendingFtsSearch)>,
    dbs: Query<(
        &Location,
        Option<&DbMemoryAnchor>,
        Option<&TaskError<DbMemoryAnchor, DbError>>,
    )>,
    mut failed: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for (entity, parent, op, work) in &pending {
        let db = parent.parent();
        let Ok((location, anchor, anchor_error)) = dbs.get(db) else {
            commands.entity(entity).try_despawn();
            continue;
        };
        if matches!(location, Location::Memory(_)) && anchor.is_none() {
            if let Some(error) = anchor_error {
                let err = error
                    .error()
                    .cloned()
                    .unwrap_or_else(|| DbError::Sqlite(error.to_string()));
                failed.write(Failed {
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
            AsyncIoTask::<Outcome, DbError>::spawn(async move {
                Outcome::try_from(SqliteFts {
                    target,
                    table,
                    query,
                    limit,
                })
            }),
        );
    }
}

fn collect_outcomes(
    completed: Populated<
        (
            Entity,
            &ChildOf,
            &Operation,
            Option<&Outcome>,
            Option<&TaskError<Outcome, DbError>>,
        ),
        Or<(Added<Outcome>, Added<TaskError<Outcome, DbError>>)>,
    >,
    mut states: Query<&mut State>,
    mut migrated: MessageWriter<MigrationCompleted>,
    mut executed: MessageWriter<ExecuteCompleted>,
    mut queried: MessageWriter<QueryCompleted>,
    mut searched: MessageWriter<FtsSearchCompleted>,
    mut failed: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for (entity, parent, op, outcome, task_error) in &completed {
        let db = parent.parent();
        if let Some(outcome) = outcome {
            match outcome {
                Outcome::Migrated {
                    version,
                    applied,
                    wal_enabled,
                } => {
                    if let Ok(mut state) = states.get_mut(db) {
                        state.schema_version = *version;
                        state.wal_enabled = *wal_enabled;
                        state.ready = true;
                    }
                    migrated.write(MigrationCompleted {
                        db,
                        version: *version,
                        applied: *applied,
                    });
                }
                Outcome::Executed {
                    rows_affected,
                    wal_enabled,
                } => {
                    if let Ok(mut state) = states.get_mut(db) {
                        state.wal_enabled = *wal_enabled;
                        state.ready = true;
                    }
                    executed.write(ExecuteCompleted {
                        db,
                        tag: op.tag.clone(),
                        rows_affected: *rows_affected,
                    });
                }
                Outcome::Queried { rows, wal_enabled } => {
                    if let Ok(mut state) = states.get_mut(db) {
                        state.wal_enabled = *wal_enabled;
                        state.ready = true;
                    }
                    queried.write(QueryCompleted {
                        db,
                        tag: op.tag.clone(),
                        rows: rows.clone(),
                    });
                }
                Outcome::FtsSearched { hits, wal_enabled } => {
                    if let Ok(mut state) = states.get_mut(db) {
                        state.wal_enabled = *wal_enabled;
                        state.ready = true;
                    }
                    searched.write(FtsSearchCompleted {
                        db,
                        tag: op.tag.clone(),
                        hits: hits.clone(),
                    });
                }
                Outcome::Transaction { .. } | Outcome::Backup { .. } => {
                    continue;
                }
                Outcome::Checkpointed => {
                    commands.entity(db).try_remove::<ShutdownBarrier>();
                }
            }
        } else if let Some(task_error) = task_error {
            let error = task_error
                .error()
                .cloned()
                .unwrap_or_else(|| DbError::Sqlite(task_error.to_string()));
            if op.kind == OperationKind::Checkpoint {
                tracing::warn!(?db, %error, "WAL checkpoint failed during shutdown");
                commands.entity(db).try_remove::<ShutdownBarrier>();
            } else {
                failed.write(Failed {
                    db,
                    tag: op.tag.clone(),
                    error,
                });
            }
        }
        commands.entity(entity).try_despawn();
    }
}
