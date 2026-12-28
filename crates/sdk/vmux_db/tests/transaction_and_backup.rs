use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_db::{
    DbBackupCompleted, DbBackupRequest, DbError, DbFailed, DbLocation, DbMigrateRequest,
    DbMigration, DbMigrationCompleted, DbParam, DbPlugin, DbQueryCompleted, DbQueryRequest, DbSet,
    DbState, DbStatement, DbTransactionCompleted, DbTransactionRequest, DbValue,
};

#[derive(Resource, Default)]
struct RecordedEvents {
    migrations: Vec<DbMigrationCompleted>,
    transactions: Vec<DbTransactionCompleted>,
    backups: Vec<DbBackupCompleted>,
    queries: Vec<DbQueryCompleted>,
    failures: Vec<DbFailed>,
}

fn capture_migrations(
    mut reader: MessageReader<DbMigrationCompleted>,
    mut out: ResMut<RecordedEvents>,
) {
    out.migrations.extend(reader.read().copied());
}

fn capture_transactions(
    mut reader: MessageReader<DbTransactionCompleted>,
    mut out: ResMut<RecordedEvents>,
) {
    out.transactions.extend(reader.read().cloned());
}

fn capture_backups(mut reader: MessageReader<DbBackupCompleted>, mut out: ResMut<RecordedEvents>) {
    out.backups.extend(reader.read().cloned());
}

fn capture_queries(mut reader: MessageReader<DbQueryCompleted>, mut out: ResMut<RecordedEvents>) {
    out.queries.extend(reader.read().cloned());
}

fn capture_failures(mut reader: MessageReader<DbFailed>, mut out: ResMut<RecordedEvents>) {
    out.failures.extend(reader.read().cloned());
}

fn build_app() -> App {
    let mut app = App::new();
    app.init_resource::<RecordedEvents>()
        .add_plugins(DbPlugin)
        .add_systems(
            Update,
            (
                capture_migrations,
                capture_transactions,
                capture_backups,
                capture_queries,
                capture_failures,
            )
                .after(DbSet::Collect),
        );
    app
}

fn wait_until(app: &mut App, mut predicate: impl FnMut(&World) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        if predicate(app.world()) {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "timed out waiting for async DbPlugin outcome"
        );
        thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn atomic_transaction_commits_multiple_tables_together() {
    let mut app = build_app();
    let db = app
        .world_mut()
        .spawn(DbLocation::Memory("tx_commit_two_tables".into()))
        .id();

    app.world_mut().write_message(DbMigrateRequest {
        db,
        migrations: vec![DbMigration {
            version: 1,
            name: "create_accounts_and_ledger".into(),
            sql: "CREATE TABLE accounts (id INTEGER PRIMARY KEY, balance INTEGER NOT NULL CHECK (balance >= 0));
                  CREATE TABLE ledger (id INTEGER PRIMARY KEY AUTOINCREMENT, account_id INTEGER NOT NULL, delta INTEGER NOT NULL);"
                .into(),
        }],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().migrations.len() == 1
    });

    app.world_mut().write_message(DbTransactionRequest {
        db,
        tag: "seed_transfer".into(),
        statements: vec![
            DbStatement {
                sql: "INSERT INTO accounts (id, balance) VALUES (?1, ?2)".into(),
                params: vec![DbParam::Integer(1), DbParam::Integer(500)],
            },
            DbStatement {
                sql: "INSERT INTO accounts (id, balance) VALUES (?1, ?2)".into(),
                params: vec![DbParam::Integer(2), DbParam::Integer(100)],
            },
            DbStatement {
                sql: "UPDATE accounts SET balance = balance - ?1 WHERE id = ?2".into(),
                params: vec![DbParam::Integer(150), DbParam::Integer(1)],
            },
            DbStatement {
                sql: "UPDATE accounts SET balance = balance + ?1 WHERE id = ?2".into(),
                params: vec![DbParam::Integer(150), DbParam::Integer(2)],
            },
            DbStatement {
                sql: "INSERT INTO ledger (account_id, delta) VALUES (?1, ?2), (?3, ?4)".into(),
                params: vec![
                    DbParam::Integer(1),
                    DbParam::Integer(-150),
                    DbParam::Integer(2),
                    DbParam::Integer(150),
                ],
            },
        ],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().transactions.len() == 1
    });

    let completed = &app.world().resource::<RecordedEvents>().transactions[0];
    assert_eq!(completed.db, db);
    assert_eq!(completed.tag, "seed_transfer");
    assert_eq!(completed.total_rows_affected, 6);
    assert!(app.world().resource::<RecordedEvents>().failures.is_empty());

    app.world_mut().write_message(DbQueryRequest {
        db,
        tag: "check_accounts".into(),
        sql: "SELECT id, balance FROM accounts ORDER BY id ASC".into(),
        params: Vec::new(),
    });
    app.world_mut().write_message(DbQueryRequest {
        db,
        tag: "check_ledger".into(),
        sql: "SELECT account_id, delta FROM ledger ORDER BY id ASC".into(),
        params: Vec::new(),
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().queries.len() == 2
    });

    let queries = &app.world().resource::<RecordedEvents>().queries;
    let accounts = queries
        .iter()
        .find(|q| q.tag == "check_accounts")
        .expect("accounts query");
    assert_eq!(accounts.rows.len(), 2);
    assert_eq!(
        accounts.rows[0].values,
        vec![DbValue::Integer(1), DbValue::Integer(350)]
    );
    assert_eq!(
        accounts.rows[1].values,
        vec![DbValue::Integer(2), DbValue::Integer(250)]
    );

    let ledger = queries
        .iter()
        .find(|q| q.tag == "check_ledger")
        .expect("ledger query");
    assert_eq!(ledger.rows.len(), 2);
    assert_eq!(
        ledger.rows[0].values,
        vec![DbValue::Integer(1), DbValue::Integer(-150)]
    );
    assert_eq!(
        ledger.rows[1].values,
        vec![DbValue::Integer(2), DbValue::Integer(150)]
    );
}

#[test]
fn atomic_transaction_rolls_back_all_statements_on_constraint_violation() {
    let mut app = build_app();
    let db = app
        .world_mut()
        .spawn(DbLocation::Memory("tx_rollback_constraint".into()))
        .id();

    app.world_mut().write_message(DbMigrateRequest {
        db,
        migrations: vec![DbMigration {
            version: 1,
            name: "create_unique_and_checked_tables".into(),
            sql: "CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL UNIQUE);
                  CREATE TABLE quotas (user_id INTEGER PRIMARY KEY, remaining INTEGER NOT NULL CHECK (remaining >= 0));"
                .into(),
        }],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().migrations.len() == 1
    });

    app.world_mut().write_message(DbTransactionRequest {
        db,
        tag: "failing_check_tx".into(),
        statements: vec![
            DbStatement {
                sql: "INSERT INTO users (id, email) VALUES (?1, ?2)".into(),
                params: vec![
                    DbParam::Integer(1),
                    DbParam::Text("alice@example.com".into()),
                ],
            },
            DbStatement {
                sql: "INSERT INTO quotas (user_id, remaining) VALUES (?1, ?2)".into(),
                params: vec![DbParam::Integer(1), DbParam::Integer(-5)],
            },
        ],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().failures.len() == 1
    });

    let check_failure = &app.world().resource::<RecordedEvents>().failures[0];
    assert_eq!(check_failure.db, db);
    assert_eq!(check_failure.tag, "failing_check_tx");
    assert!(matches!(check_failure.error, DbError::Sqlite(_)));
    assert!(
        app.world()
            .resource::<RecordedEvents>()
            .transactions
            .is_empty()
    );

    app.world_mut().write_message(DbTransactionRequest {
        db,
        tag: "failing_unique_tx".into(),
        statements: vec![
            DbStatement {
                sql: "INSERT INTO users (id, email) VALUES (?1, ?2)".into(),
                params: vec![DbParam::Integer(2), DbParam::Text("bob@example.com".into())],
            },
            DbStatement {
                sql: "INSERT INTO users (id, email) VALUES (?1, ?2)".into(),
                params: vec![DbParam::Integer(3), DbParam::Text("bob@example.com".into())],
            },
        ],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().failures.len() == 2
    });
    assert!(matches!(
        app.world().resource::<RecordedEvents>().failures[1].error,
        DbError::Sqlite(_)
    ));

    app.world_mut().write_message(DbQueryRequest {
        db,
        tag: "verify_zero_users".into(),
        sql: "SELECT COUNT(*) FROM users".into(),
        params: Vec::new(),
    });
    app.world_mut().write_message(DbQueryRequest {
        db,
        tag: "verify_zero_quotas".into(),
        sql: "SELECT COUNT(*) FROM quotas".into(),
        params: Vec::new(),
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().queries.len() == 2
    });

    let queries = &app.world().resource::<RecordedEvents>().queries;
    let user_count = queries
        .iter()
        .find(|q| q.tag == "verify_zero_users")
        .expect("user count query");
    assert_eq!(user_count.rows[0].values, vec![DbValue::Integer(0)]);

    let quota_count = queries
        .iter()
        .find(|q| q.tag == "verify_zero_quotas")
        .expect("quota count query");
    assert_eq!(quota_count.rows[0].values, vec![DbValue::Integer(0)]);
}

#[test]
fn wal_safe_online_backup_produces_standalone_readable_snapshot() {
    let temp = tempfile::tempdir().expect("tempdir");
    let live_path = temp.path().join("live.sqlite");
    let backup_path = temp.path().join("snapshots/nested/backup.sqlite");

    let mut app = build_app();
    let live_db = app.world_mut().spawn(DbLocation::File(live_path)).id();

    app.world_mut().write_message(DbMigrateRequest {
        db: live_db,
        migrations: vec![DbMigration {
            version: 1,
            name: "create_notes".into(),
            sql: "CREATE TABLE notes (id INTEGER PRIMARY KEY, title TEXT NOT NULL);".into(),
        }],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().migrations.len() == 1
    });
    assert!(
        app.world()
            .get::<DbState>(live_db)
            .expect("DbState")
            .wal_enabled
    );

    app.world_mut().write_message(DbTransactionRequest {
        db: live_db,
        tag: "insert_notes".into(),
        statements: vec![
            DbStatement {
                sql: "INSERT INTO notes (id, title) VALUES (?1, ?2)".into(),
                params: vec![DbParam::Integer(1), DbParam::Text("first".into())],
            },
            DbStatement {
                sql: "INSERT INTO notes (id, title) VALUES (?1, ?2)".into(),
                params: vec![DbParam::Integer(2), DbParam::Text("second".into())],
            },
        ],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().transactions.len() == 1
    });

    app.world_mut().write_message(DbBackupRequest {
        db: live_db,
        tag: "nightly_backup".into(),
        destination: backup_path.clone(),
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().backups.len() == 1
    });

    let backup = &app.world().resource::<RecordedEvents>().backups[0];
    assert_eq!(backup.db, live_db);
    assert_eq!(backup.tag, "nightly_backup");
    assert_eq!(backup.destination, backup_path);
    assert!(backup.byte_len > 0);
    assert!(backup_path.is_file());

    app.world_mut().write_message(DbBackupRequest {
        db: live_db,
        tag: "duplicate_backup".into(),
        destination: backup_path.clone(),
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().failures.len() == 1
    });
    assert!(matches!(
        app.world().resource::<RecordedEvents>().failures[0].error,
        DbError::InvalidQuery(_)
    ));

    let backup_db = app.world_mut().spawn(DbLocation::File(backup_path)).id();
    app.world_mut().write_message(DbQueryRequest {
        db: backup_db,
        tag: "read_backup".into(),
        sql: "SELECT id, title FROM notes ORDER BY id ASC".into(),
        params: Vec::new(),
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().queries.len() == 1
    });

    let rows = &app.world().resource::<RecordedEvents>().queries[0].rows;
    assert_eq!(rows.len(), 2);
    assert_eq!(
        rows[0].values,
        vec![DbValue::Integer(1), DbValue::Text("first".into())]
    );
    assert_eq!(
        rows[1].values,
        vec![DbValue::Integer(2), DbValue::Text("second".into())]
    );
}

#[test]
fn missing_db_entity_for_transaction_and_backup_emits_db_failed() {
    let temp = tempfile::tempdir().expect("tempdir");
    let mut app = build_app();
    let ghost = app.world_mut().spawn_empty().id();
    app.world_mut().despawn(ghost);

    app.world_mut().write_message(DbTransactionRequest {
        db: ghost,
        tag: "ghost_tx".into(),
        statements: vec![DbStatement {
            sql: "SELECT 1".into(),
            params: Vec::new(),
        }],
    });
    app.world_mut().write_message(DbBackupRequest {
        db: ghost,
        tag: "ghost_backup".into(),
        destination: temp.path().join("ghost.sqlite"),
    });
    app.update();

    let failures = &app.world().resource::<RecordedEvents>().failures;
    assert_eq!(failures.len(), 2);
    assert_eq!(failures[0].db, ghost);
    assert_eq!(failures[0].tag, "ghost_tx");
    assert_eq!(failures[0].error, DbError::DbNotFound(ghost));
    assert_eq!(failures[1].db, ghost);
    assert_eq!(failures[1].tag, "ghost_backup");
    assert_eq!(failures[1].error, DbError::DbNotFound(ghost));
}
