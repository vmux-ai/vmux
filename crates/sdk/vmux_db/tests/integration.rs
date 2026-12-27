use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::component::StorageType;
use bevy_ecs::prelude::*;
use vmux_db::{
    DbError, DbExecuteCompleted, DbExecuteRequest, DbFailed, DbFtsSearchCompleted,
    DbFtsSearchRequest, DbLocation, DbMigrateRequest, DbMigration, DbMigrationCompleted, DbOutcome,
    DbParam, DbPlugin, DbQueryCompleted, DbQueryRequest, DbSet, DbState, DbValue,
};
use vmux_ecs::{Shutdown, ShutdownBarrier, ShutdownComplete};

#[derive(Resource, Default)]
struct RecordedEvents {
    migrations: Vec<DbMigrationCompleted>,
    executes: Vec<DbExecuteCompleted>,
    queries: Vec<DbQueryCompleted>,
    searches: Vec<DbFtsSearchCompleted>,
    failures: Vec<DbFailed>,
}

fn capture_migrations(
    mut reader: MessageReader<DbMigrationCompleted>,
    mut out: ResMut<RecordedEvents>,
) {
    out.migrations.extend(reader.read().copied());
}

fn capture_executes(
    mut reader: MessageReader<DbExecuteCompleted>,
    mut out: ResMut<RecordedEvents>,
) {
    out.executes.extend(reader.read().cloned());
}

fn capture_queries(mut reader: MessageReader<DbQueryCompleted>, mut out: ResMut<RecordedEvents>) {
    out.queries.extend(reader.read().cloned());
}

fn capture_searches(
    mut reader: MessageReader<DbFtsSearchCompleted>,
    mut out: ResMut<RecordedEvents>,
) {
    out.searches.extend(reader.read().cloned());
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
                capture_executes,
                capture_queries,
                capture_searches,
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
fn db_outcome_uses_sparse_set_storage() {
    let mut world = World::new();
    let id = world.register_component::<DbOutcome>();
    let info = world
        .components()
        .get_info(id)
        .expect("DbOutcome registered");
    assert_eq!(info.storage_type(), StorageType::SparseSet);
}

#[test]
fn versioned_migrations_are_idempotent_and_rollback_atomically_on_failure() {
    let temp = tempfile::tempdir().expect("tempdir");
    let db_path = temp.path().join("migrations.sqlite");
    let mut app = build_app();
    let db = app.world_mut().spawn(DbLocation::File(db_path)).id();

    let v1_v2 = vec![
        DbMigration {
            version: 1,
            name: "create_items".into(),
            sql: "CREATE TABLE items (id INTEGER PRIMARY KEY, title TEXT NOT NULL);".into(),
        },
        DbMigration {
            version: 2,
            name: "seed_item".into(),
            sql: "INSERT INTO items (id, title) VALUES (1, 'alpha');".into(),
        },
    ];

    app.world_mut().write_message(DbMigrateRequest {
        db,
        migrations: v1_v2.clone(),
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().migrations.len() == 1
    });

    let first = app.world().resource::<RecordedEvents>().migrations[0];
    assert_eq!(first.db, db);
    assert_eq!(first.version, 2);
    assert_eq!(first.applied, 2);

    let state = app.world().get::<DbState>(db).copied().expect("DbState");
    assert_eq!(state.schema_version, 2);
    assert!(state.wal_enabled);
    assert!(state.ready);

    app.world_mut().write_message(DbMigrateRequest {
        db,
        migrations: v1_v2.clone(),
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().migrations.len() == 2
    });

    let rerun = app.world().resource::<RecordedEvents>().migrations[1];
    assert_eq!(rerun.version, 2);
    assert_eq!(rerun.applied, 0);

    let mut broken = v1_v2.clone();
    broken.push(DbMigration {
        version: 3,
        name: "broken_atomic".into(),
        sql: "INSERT INTO items (id, title) VALUES (2, 'should_rollback'); THIS IS INVALID SQL;"
            .into(),
    });
    app.world_mut().write_message(DbMigrateRequest {
        db,
        migrations: broken,
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().failures.len() == 1
    });

    let failure = &app.world().resource::<RecordedEvents>().failures[0];
    assert_eq!(failure.db, db);
    assert!(matches!(
        failure.error,
        DbError::MigrationFailed { version: 3, .. }
    ));

    app.world_mut().write_message(DbQueryRequest {
        db,
        tag: "verify_rollback".into(),
        sql: "SELECT id, title FROM items ORDER BY id ASC".into(),
        params: Vec::new(),
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().queries.len() == 1
    });

    let rows = &app.world().resource::<RecordedEvents>().queries[0].rows;
    assert_eq!(rows.len(), 1);
    assert_eq!(
        rows[0].values,
        vec![DbValue::Integer(1), DbValue::Text("alpha".into())]
    );

    app.world_mut().write_message(DbMigrateRequest {
        db,
        migrations: vec![
            DbMigration {
                version: 2,
                name: "out_of_order".into(),
                sql: "SELECT 1;".into(),
            },
            DbMigration {
                version: 1,
                name: "earlier".into(),
                sql: "SELECT 1;".into(),
            },
        ],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().failures.len() == 2
    });
    assert_eq!(
        app.world().resource::<RecordedEvents>().failures[1].error,
        DbError::InvalidMigrationOrder
    );
}

#[test]
fn parameterized_execute_and_query_round_trip_all_value_types_in_memory() {
    let mut app = build_app();
    let db = app
        .world_mut()
        .spawn(DbLocation::Memory("round_trip_types".into()))
        .id();

    app.world_mut().write_message(DbMigrateRequest {
        db,
        migrations: vec![DbMigration {
            version: 1,
            name: "typed_table".into(),
            sql: "CREATE TABLE records (
                id INTEGER PRIMARY KEY,
                opt_val TEXT,
                count INTEGER NOT NULL,
                score REAL NOT NULL,
                label TEXT NOT NULL,
                payload BLOB NOT NULL
            );"
            .into(),
        }],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().migrations.len() == 1
    });

    let raw_bytes = vec![0xDE, 0xAD, 0xBE, 0xEF];
    app.world_mut().write_message(DbExecuteRequest {
        db,
        tag: "insert_record".into(),
        sql: "INSERT INTO records (id, opt_val, count, score, label, payload) VALUES (?1, ?2, ?3, ?4, ?5, ?6)"
            .into(),
        params: vec![
            DbParam::Integer(10),
            DbParam::Null,
            DbParam::Integer(-42),
            DbParam::Real(3.25),
            DbParam::Text("hello sqlite".into()),
            DbParam::Blob(raw_bytes.clone()),
        ],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().executes.len() == 1
    });

    let exec = &app.world().resource::<RecordedEvents>().executes[0];
    assert_eq!(exec.tag, "insert_record");
    assert_eq!(exec.rows_affected, 1);

    app.world_mut().write_message(DbQueryRequest {
        db,
        tag: "fetch_record".into(),
        sql: "SELECT id, opt_val, count, score, label, payload FROM records WHERE id = ?1".into(),
        params: vec![DbParam::Integer(10)],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().queries.len() == 1
    });

    let query = &app.world().resource::<RecordedEvents>().queries[0];
    assert_eq!(query.tag, "fetch_record");
    assert_eq!(query.rows.len(), 1);
    assert_eq!(
        query.rows[0].columns,
        vec!["id", "opt_val", "count", "score", "label", "payload"]
    );
    assert_eq!(
        query.rows[0].values,
        vec![
            DbValue::Integer(10),
            DbValue::Null,
            DbValue::Integer(-42),
            DbValue::Real(3.25),
            DbValue::Text("hello sqlite".into()),
            DbValue::Blob(raw_bytes),
        ]
    );
}

#[test]
fn wal_mode_supports_concurrent_reads_and_writes_and_shutdown_checkpoint() {
    let temp = tempfile::tempdir().expect("tempdir");
    let db_path = temp.path().join("concurrent_wal.sqlite");
    let mut app = build_app();
    let db = app.world_mut().spawn(DbLocation::File(db_path)).id();

    app.world_mut().write_message(DbMigrateRequest {
        db,
        migrations: vec![DbMigration {
            version: 1,
            name: "create_events".into(),
            sql: "CREATE TABLE events (id INTEGER PRIMARY KEY AUTOINCREMENT, body TEXT NOT NULL);"
                .into(),
        }],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().migrations.len() == 1
    });
    assert!(app.world().get::<DbState>(db).expect("DbState").wal_enabled);

    for idx in 0..8 {
        app.world_mut().write_message(DbExecuteRequest {
            db,
            tag: format!("write_{idx}"),
            sql: "INSERT INTO events (body) VALUES (?1)".into(),
            params: vec![DbParam::Text(format!("event-{idx}"))],
        });
        app.world_mut().write_message(DbQueryRequest {
            db,
            tag: format!("read_{idx}"),
            sql: "SELECT COUNT(*) AS total FROM events".into(),
            params: Vec::new(),
        });
    }

    wait_until(&mut app, |world| {
        let recorded = world.resource::<RecordedEvents>();
        recorded.executes.len() == 8 && recorded.queries.len() == 8
    });
    assert!(app.world().resource::<RecordedEvents>().failures.is_empty());

    app.world_mut().write_message(DbQueryRequest {
        db,
        tag: "final_count".into(),
        sql: "SELECT COUNT(*) AS total FROM events".into(),
        params: Vec::new(),
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().queries.len() == 9
    });
    let final_query = app
        .world()
        .resource::<RecordedEvents>()
        .queries
        .last()
        .expect("final query");
    assert_eq!(final_query.rows[0].values, vec![DbValue::Integer(8)]);

    app.world_mut().run_schedule(Shutdown);
    assert!(app.world().get::<ShutdownBarrier>(db).is_some());
    wait_until(&mut app, |world| world.get::<ShutdownBarrier>(db).is_none());
    app.world_mut().run_schedule(ShutdownComplete);
}

#[test]
fn fts5_full_text_search_supports_prefix_phrase_bm25_and_rejects_bad_table_names() {
    let mut app = build_app();
    let db = app
        .world_mut()
        .spawn(DbLocation::Memory("fts5_search_test".into()))
        .id();

    app.world_mut().write_message(DbMigrateRequest {
        db,
        migrations: vec![DbMigration {
            version: 1,
            name: "create_fts5".into(),
            sql: "CREATE VIRTUAL TABLE notes_fts USING fts5(title, body);
                  INSERT INTO notes_fts(rowid, title, body) VALUES
                    (1, 'Bevy ECS Guide', 'Pure data oriented ECS architecture with fast queries'),
                    (2, 'SQLite WAL', 'Write ahead logging enables concurrent readers and writers'),
                    (3, 'Bevy ECS Patterns', 'Bevy ECS components and Bevy ECS systems power Vmux');".into(),
        }],
    });
    wait_until(&mut app, |world| {
        world.resource::<RecordedEvents>().migrations.len() == 1
    });

    app.world_mut().write_message(DbFtsSearchRequest {
        db,
        tag: "prefix_search".into(),
        table: "notes_fts".into(),
        query: "arch*".into(),
        limit: 10,
    });
    app.world_mut().write_message(DbFtsSearchRequest {
        db,
        tag: "phrase_search".into(),
        table: "notes_fts".into(),
        query: "\"Bevy ECS\"".into(),
        limit: 10,
    });
    app.world_mut().write_message(DbFtsSearchRequest {
        db,
        tag: "injection_attempt".into(),
        table: "notes_fts; DROP TABLE notes_fts;--".into(),
        query: "Bevy".into(),
        limit: 5,
    });

    wait_until(&mut app, |world| {
        let recorded = world.resource::<RecordedEvents>();
        recorded.searches.len() == 2 && recorded.failures.len() == 1
    });

    let recorded = app.world().resource::<RecordedEvents>();
    let prefix = recorded
        .searches
        .iter()
        .find(|entry| entry.tag == "prefix_search")
        .expect("prefix search result");
    assert_eq!(prefix.hits.len(), 1);
    assert_eq!(prefix.hits[0].row_id, 1);
    assert_eq!(prefix.hits[0].fields[0], "Bevy ECS Guide");

    let phrase = recorded
        .searches
        .iter()
        .find(|entry| entry.tag == "phrase_search")
        .expect("phrase search result");
    assert_eq!(phrase.hits.len(), 2);
    assert!(phrase.hits[0].rank <= phrase.hits[1].rank);
    assert_eq!(phrase.hits[0].row_id, 3);

    let failed = &recorded.failures[0];
    assert_eq!(failed.tag, "injection_attempt");
    assert!(matches!(failed.error, DbError::InvalidQuery(_)));
}

#[test]
fn missing_db_entity_emits_db_not_found_error() {
    let mut app = build_app();
    let ghost = app.world_mut().spawn_empty().id();
    app.world_mut().despawn(ghost);

    app.world_mut().write_message(DbQueryRequest {
        db: ghost,
        tag: "ghost_query".into(),
        sql: "SELECT 1".into(),
        params: Vec::new(),
    });
    app.update();

    let failures = &app.world().resource::<RecordedEvents>().failures;
    assert_eq!(failures.len(), 1);
    assert_eq!(failures[0].db, ghost);
    assert_eq!(failures[0].tag, "ghost_query");
    assert_eq!(failures[0].error, DbError::DbNotFound(ghost));
}
