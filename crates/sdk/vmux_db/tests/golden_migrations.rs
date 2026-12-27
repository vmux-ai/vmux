use std::ffi::OsString;
use std::fs;
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use rusqlite::Connection;
use tempfile::tempdir;
use vmux_db::{
    DbError, DbExecuteCompleted, DbExecuteRequest, DbFailed, DbFtsSearchCompleted,
    DbFtsSearchRequest, DbLocation, DbMigrateRequest, DbMigration, DbMigrationCompleted, DbParam,
    DbPlugin, DbQueryCompleted, DbQueryRequest, DbRow, DbSet, DbState, DbValue,
};
use vmux_ecs::{Shutdown, ShutdownBarrier, ShutdownComplete};

const V1_SQL: &str = include_str!("fixtures/v1_notes_schema.sql");
const V2_SQL: &str = include_str!("fixtures/v2_add_tags_and_summary.sql");
const V3_SQL: &str = include_str!("fixtures/v3_rebuild_fts5.sql");

const V1_GOLDEN_DIGEST: &str = "fc34addba45b041b";
const V2_GOLDEN_DIGEST: &str = "f3f25f837057f315";
const V3_GOLDEN_DIGEST: &str = "b78cd10fd00c7a0a";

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

fn fnv1a_hex(source: &str) -> String {
    let normalized = source.replace("\r\n", "\n");
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in normalized.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}")
}

fn v1_migration() -> DbMigration {
    DbMigration {
        version: 1,
        name: "v1_notes_schema".into(),
        sql: V1_SQL.into(),
    }
}

fn v2_migration() -> DbMigration {
    DbMigration {
        version: 2,
        name: "v2_add_tags_and_summary".into(),
        sql: V2_SQL.into(),
    }
}

fn v3_migration() -> DbMigration {
    DbMigration {
        version: 3,
        name: "v3_rebuild_fts5".into(),
        sql: V3_SQL.into(),
    }
}

fn all_migrations() -> Vec<DbMigration> {
    vec![v1_migration(), v2_migration(), v3_migration()]
}

fn run_migrate(app: &mut App, db: Entity, migrations: Vec<DbMigration>) -> DbMigrationCompleted {
    let expected = app.world().resource::<RecordedEvents>().migrations.len() + 1;
    app.world_mut()
        .write_message(DbMigrateRequest { db, migrations });
    wait_until(app, |world| {
        world.resource::<RecordedEvents>().migrations.len() == expected
    });
    *app.world()
        .resource::<RecordedEvents>()
        .migrations
        .last()
        .expect("migration completion")
}

fn run_execute(
    app: &mut App,
    db: Entity,
    tag: &str,
    sql: &str,
    params: Vec<DbParam>,
) -> DbExecuteCompleted {
    let expected = app.world().resource::<RecordedEvents>().executes.len() + 1;
    app.world_mut().write_message(DbExecuteRequest {
        db,
        tag: tag.into(),
        sql: sql.into(),
        params,
    });
    wait_until(app, |world| {
        world.resource::<RecordedEvents>().executes.len() == expected
    });
    app.world()
        .resource::<RecordedEvents>()
        .executes
        .last()
        .cloned()
        .expect("execute completion")
}

fn run_query(app: &mut App, db: Entity, tag: &str, sql: &str, params: Vec<DbParam>) -> Vec<DbRow> {
    let expected = app.world().resource::<RecordedEvents>().queries.len() + 1;
    app.world_mut().write_message(DbQueryRequest {
        db,
        tag: tag.into(),
        sql: sql.into(),
        params,
    });
    wait_until(app, |world| {
        world.resource::<RecordedEvents>().queries.len() == expected
    });
    app.world()
        .resource::<RecordedEvents>()
        .queries
        .last()
        .expect("query completion")
        .rows
        .clone()
}

fn run_fts_search(
    app: &mut App,
    db: Entity,
    tag: &str,
    table: &str,
    query: &str,
    limit: usize,
) -> DbFtsSearchCompleted {
    let expected = app.world().resource::<RecordedEvents>().searches.len() + 1;
    app.world_mut().write_message(DbFtsSearchRequest {
        db,
        tag: tag.into(),
        table: table.into(),
        query: query.into(),
        limit,
    });
    wait_until(app, |world| {
        world.resource::<RecordedEvents>().searches.len() == expected
    });
    app.world()
        .resource::<RecordedEvents>()
        .searches
        .last()
        .cloned()
        .expect("fts completion")
}

fn expect_migrate_failure(app: &mut App, db: Entity, migrations: Vec<DbMigration>) -> DbFailed {
    let expected = app.world().resource::<RecordedEvents>().failures.len() + 1;
    app.world_mut()
        .write_message(DbMigrateRequest { db, migrations });
    wait_until(app, |world| {
        world.resource::<RecordedEvents>().failures.len() == expected
    });
    app.world()
        .resource::<RecordedEvents>()
        .failures
        .last()
        .cloned()
        .expect("failure message")
}

fn shutdown_db(app: &mut App, db: Entity) {
    app.world_mut().run_schedule(Shutdown);
    assert!(app.world().get::<ShutdownBarrier>(db).is_some());
    wait_until(app, |world| world.get::<ShutdownBarrier>(db).is_none());
    app.world_mut().run_schedule(ShutdownComplete);
}

fn sidecar_path(db_path: &Path, suffix: &str) -> PathBuf {
    let mut name = OsString::from(db_path.as_os_str());
    name.push(suffix);
    PathBuf::from(name)
}

#[test]
fn golden_sql_fixtures_match_pinned_digests() {
    assert_eq!(fnv1a_hex(V1_SQL), V1_GOLDEN_DIGEST);
    assert_eq!(fnv1a_hex(V2_SQL), V2_GOLDEN_DIGEST);
    assert_eq!(fnv1a_hex(V3_SQL), V3_GOLDEN_DIGEST);
}

#[test]
fn forward_migration_v1_to_v2_to_v3_preserves_rows_and_rebuilds_fts5() {
    let temp = tempdir().expect("tempdir");
    let db_path = temp.path().join("forward_golden.sqlite");
    let mut app = build_app();
    let db = app.world_mut().spawn(DbLocation::File(db_path)).id();

    let m1 = run_migrate(&mut app, db, vec![v1_migration()]);
    assert_eq!(m1.version, 1);
    assert_eq!(m1.applied, 1);
    let v1_state = app.world().get::<DbState>(db).copied().expect("DbState");
    assert_eq!(
        v1_state,
        DbState {
            schema_version: 1,
            wal_enabled: true,
            ready: true,
        }
    );

    let v1_hits = run_fts_search(&mut app, db, "v1_fts", "notes_fts", "canonical", 10);
    assert_eq!(v1_hits.hits.len(), 1);
    assert_eq!(v1_hits.hits[0].row_id, 1);
    assert_eq!(v1_hits.hits[0].fields.len(), 2);

    let inserted = run_execute(
        &mut app,
        db,
        "insert_v1_user_row",
        "INSERT INTO notes (id, title, body) VALUES (?1, ?2, ?3)",
        vec![
            DbParam::Integer(4),
            DbParam::Text("User Draft".into()),
            DbParam::Text("Created while running on schema v1".into()),
        ],
    );
    assert_eq!(inserted.rows_affected, 1);

    let m2 = run_migrate(&mut app, db, vec![v1_migration(), v2_migration()]);
    assert_eq!(m2.version, 2);
    assert_eq!(m2.applied, 1);
    assert_eq!(
        app.world()
            .get::<DbState>(db)
            .expect("DbState")
            .schema_version,
        2
    );

    let row4_defaults = run_query(
        &mut app,
        db,
        "check_row4_v2_defaults",
        "SELECT title, tags, summary, archived FROM notes WHERE id = 4",
        Vec::new(),
    );
    assert_eq!(row4_defaults.len(), 1);
    assert_eq!(
        row4_defaults[0].values,
        vec![
            DbValue::Text("User Draft".into()),
            DbValue::Text(String::new()),
            DbValue::Text(String::new()),
            DbValue::Integer(0),
        ]
    );

    run_execute(
        &mut app,
        db,
        "tag_row4",
        "UPDATE notes SET tags = ?1, summary = ?2 WHERE id = 4",
        vec![
            DbParam::Text("draft,roadmap".into()),
            DbParam::Text("Pending user draft".into()),
        ],
    );

    let m3 = run_migrate(&mut app, db, all_migrations());
    assert_eq!(m3.version, 3);
    assert_eq!(m3.applied, 1);
    assert_eq!(
        app.world()
            .get::<DbState>(db)
            .expect("DbState")
            .schema_version,
        3
    );

    let tag_hits = run_fts_search(&mut app, db, "v3_tag_search", "notes_fts", "roadmap", 10);
    assert_eq!(tag_hits.hits.len(), 1);
    assert_eq!(tag_hits.hits[0].row_id, 4);
    assert_eq!(
        tag_hits.hits[0].fields,
        vec![
            "User Draft".to_string(),
            "Created while running on schema v1".to_string(),
            "draft,roadmap".to_string(),
            "Pending user draft".to_string(),
        ]
    );

    let summary_hits = run_fts_search(
        &mut app,
        db,
        "v3_summary_search",
        "notes_fts",
        "invariants",
        10,
    );
    assert_eq!(summary_hits.hits.len(), 1);
    assert_eq!(summary_hits.hits[0].row_id, 2);

    run_execute(
        &mut app,
        db,
        "insert_v3_row",
        "INSERT INTO notes (id, title, body, tags, summary) VALUES (?1, ?2, ?3, ?4, ?5)",
        vec![
            DbParam::Integer(5),
            DbParam::Text("Post Migration Note".into()),
            DbParam::Text("Indexed immediately by v3 trigger".into()),
            DbParam::Text("fresh,trigger".into()),
            DbParam::Text("Live v3 write".into()),
        ],
    );
    let live_hits = run_fts_search(&mut app, db, "v3_live_search", "notes_fts", "trigger", 10);
    assert_eq!(live_hits.hits.len(), 1);
    assert_eq!(live_hits.hits[0].row_id, 5);

    let ledger = run_query(
        &mut app,
        db,
        "ledger_check",
        "SELECT version, name FROM _vmux_migrations ORDER BY version ASC",
        Vec::new(),
    );
    assert_eq!(ledger.len(), 3);
    assert_eq!(
        ledger[0].values,
        vec![DbValue::Integer(1), DbValue::Text("v1_notes_schema".into())]
    );
    assert_eq!(
        ledger[1].values,
        vec![
            DbValue::Integer(2),
            DbValue::Text("v2_add_tags_and_summary".into())
        ]
    );
    assert_eq!(
        ledger[2].values,
        vec![DbValue::Integer(3), DbValue::Text("v3_rebuild_fts5".into())]
    );
    assert!(app.world().resource::<RecordedEvents>().failures.is_empty());
}

#[test]
fn reopening_already_migrated_database_is_idempotent() {
    let temp = tempdir().expect("tempdir");
    let db_path = temp.path().join("idempotent_reopen.sqlite");

    let (initial_notes, initial_ledger) = {
        let mut app = build_app();
        let db = app
            .world_mut()
            .spawn(DbLocation::File(db_path.clone()))
            .id();
        let first = run_migrate(&mut app, db, all_migrations());
        assert_eq!(first.version, 3);
        assert_eq!(first.applied, 3);

        let notes = run_query(
            &mut app,
            db,
            "initial_notes",
            "SELECT id, title, body, tags, summary, archived FROM notes ORDER BY id ASC",
            Vec::new(),
        );
        let ledger = run_query(
            &mut app,
            db,
            "initial_ledger",
            "SELECT version, name, applied_at FROM _vmux_migrations ORDER BY version ASC",
            Vec::new(),
        );
        shutdown_db(&mut app, db);
        (notes, ledger)
    };

    let mut reopened = build_app();
    let db = reopened.world_mut().spawn(DbLocation::File(db_path)).id();
    let rerun = run_migrate(&mut reopened, db, all_migrations());
    assert_eq!(rerun.version, 3);
    assert_eq!(rerun.applied, 0);
    assert_eq!(
        reopened.world().get::<DbState>(db).copied(),
        Some(DbState {
            schema_version: 3,
            wal_enabled: true,
            ready: true,
        })
    );

    let reopened_notes = run_query(
        &mut reopened,
        db,
        "reopened_notes",
        "SELECT id, title, body, tags, summary, archived FROM notes ORDER BY id ASC",
        Vec::new(),
    );
    let reopened_ledger = run_query(
        &mut reopened,
        db,
        "reopened_ledger",
        "SELECT version, name, applied_at FROM _vmux_migrations ORDER BY version ASC",
        Vec::new(),
    );
    assert_eq!(reopened_notes, initial_notes);
    assert_eq!(reopened_ledger, initial_ledger);
    assert!(
        reopened
            .world()
            .resource::<RecordedEvents>()
            .failures
            .is_empty()
    );
}

fn verify_recovered_wal_db(db_path: PathBuf) {
    let mut app = build_app();
    let db = app.world_mut().spawn(DbLocation::File(db_path)).id();

    let migrated = run_migrate(&mut app, db, all_migrations());
    assert_eq!(migrated.version, 3);
    assert_eq!(migrated.applied, 0);
    assert!(app.world().get::<DbState>(db).expect("DbState").wal_enabled);

    let rows = run_query(
        &mut app,
        db,
        "recovered_notes",
        "SELECT id, title, tags FROM notes ORDER BY id ASC",
        Vec::new(),
    );
    assert_eq!(rows.len(), 5);
    assert_eq!(
        rows[3].values,
        vec![
            DbValue::Integer(10),
            DbValue::Text("WAL Recovery Alpha".into()),
            DbValue::Text("wal,recovery".into()),
        ]
    );
    assert_eq!(
        rows[4].values,
        vec![
            DbValue::Integer(11),
            DbValue::Text("WAL Recovery Beta".into()),
            DbValue::Text("wal,durability".into()),
        ]
    );

    let hits = run_fts_search(&mut app, db, "wal_fts", "notes_fts", "uncheckpointed", 10);
    assert_eq!(hits.hits.len(), 1);
    assert_eq!(hits.hits[0].row_id, 10);

    let integrity = run_query(
        &mut app,
        db,
        "integrity_check",
        "PRAGMA integrity_check;",
        Vec::new(),
    );
    assert_eq!(integrity.len(), 1);
    assert_eq!(integrity[0].values, vec![DbValue::Text("ok".into())]);
    assert!(app.world().resource::<RecordedEvents>().failures.is_empty());

    shutdown_db(&mut app, db);
}

#[test]
fn wal_recovery_after_unclean_checkpoint_and_torn_trailing_frame() {
    let temp = tempdir().expect("tempdir");
    let source_db = temp.path().join("source.sqlite");

    {
        let mut app = build_app();
        let db = app
            .world_mut()
            .spawn(DbLocation::File(source_db.clone()))
            .id();
        run_migrate(&mut app, db, all_migrations());
        shutdown_db(&mut app, db);
    }

    let recovered_db = temp.path().join("recovered.sqlite");
    let torn_db = temp.path().join("torn.sqlite");
    {
        let conn = Connection::open(&source_db).expect("open raw sqlite");
        conn.execute_batch(
            "PRAGMA journal_mode = WAL; PRAGMA synchronous = FULL; PRAGMA wal_autocheckpoint = 0;",
        )
        .expect("configure uncheckpointed wal");
        conn.execute(
            "INSERT INTO notes (id, title, body, tags, summary) VALUES (?1, ?2, ?3, ?4, ?5)",
            (
                10_i64,
                "WAL Recovery Alpha",
                "Committed directly into uncheckpointed WAL frame",
                "wal,recovery",
                "Unclean checkpoint test",
            ),
        )
        .expect("insert wal row 10");
        conn.execute(
            "INSERT INTO notes (id, title, body, tags, summary) VALUES (?1, ?2, ?3, ?4, ?5)",
            (
                11_i64,
                "WAL Recovery Beta",
                "Second committed WAL frame surviving crash",
                "wal,durability",
                "Crash recovery verification",
            ),
        )
        .expect("insert wal row 11");

        let source_wal = sidecar_path(&source_db, "-wal");
        assert!(
            fs::metadata(&source_wal).expect("wal metadata").len() > 0,
            "expected non-empty uncheckpointed WAL file"
        );

        fs::copy(&source_db, &recovered_db).expect("copy db for unclean crash");
        fs::copy(&source_wal, sidecar_path(&recovered_db, "-wal")).expect("copy wal without shm");

        fs::copy(&source_db, &torn_db).expect("copy db for torn wal");
        let torn_wal = sidecar_path(&torn_db, "-wal");
        fs::copy(&source_wal, &torn_wal).expect("copy wal for torn append");
        let mut file = OpenOptions::new()
            .append(true)
            .open(&torn_wal)
            .expect("open torn wal");
        file.write_all(&[0xA5; 128])
            .expect("append torn trailing bytes");
        file.sync_all().expect("sync torn wal");
    }

    verify_recovered_wal_db(recovered_db);
    verify_recovered_wal_db(torn_db);
}

#[test]
fn version_and_checksum_mismatch_rejects_cleanly_without_corrupting_rows() {
    let temp = tempdir().expect("tempdir");
    let db_path = temp.path().join("mismatch_guard.sqlite");
    let mut app = build_app();
    let db = app.world_mut().spawn(DbLocation::File(db_path)).id();

    run_migrate(&mut app, db, all_migrations());
    for (version, digest) in [
        (1_i64, V1_GOLDEN_DIGEST),
        (2_i64, V2_GOLDEN_DIGEST),
        (3_i64, V3_GOLDEN_DIGEST),
    ] {
        run_execute(
            &mut app,
            db,
            "record_checksum",
            "INSERT INTO _schema_checksums (version, digest) VALUES (?1, ?2)",
            vec![DbParam::Integer(version), DbParam::Text(digest.into())],
        );
    }

    let baseline_notes = run_query(
        &mut app,
        db,
        "baseline_notes",
        "SELECT id, title, body, tags, summary, archived FROM notes ORDER BY id ASC",
        Vec::new(),
    );
    let baseline_revisions = run_query(
        &mut app,
        db,
        "baseline_revisions",
        "SELECT id, note_id, revision, checksum FROM note_revisions ORDER BY id ASC",
        Vec::new(),
    );

    let out_of_order = expect_migrate_failure(
        &mut app,
        db,
        vec![v1_migration(), v3_migration(), v2_migration()],
    );
    assert_eq!(out_of_order.error, DbError::InvalidMigrationOrder);

    let duplicate_ver = expect_migrate_failure(
        &mut app,
        db,
        vec![v1_migration(), v2_migration(), v2_migration()],
    );
    assert_eq!(duplicate_ver.error, DbError::InvalidMigrationOrder);

    let zero_ver = expect_migrate_failure(
        &mut app,
        db,
        vec![DbMigration {
            version: 0,
            name: "invalid_zero".into(),
            sql: "SELECT 1;".into(),
        }],
    );
    assert_eq!(zero_ver.error, DbError::InvalidMigrationOrder);

    let mut checksum_mismatch = all_migrations();
    checksum_mismatch.push(DbMigration {
        version: 4,
        name: "v4_checksum_guarded".into(),
        sql: "UPDATE notes SET title = 'CORRUPTED' WHERE id = 1;
              INSERT INTO notes (id, title, body, tags, summary)
              VALUES (99, 'Phantom', 'Must roll back', 'bad', 'bad');
              CREATE TEMP TABLE _checksum_probe (version INTEGER NOT NULL, expected TEXT NOT NULL);
              CREATE TEMP TRIGGER _verify_checksum BEFORE INSERT ON _checksum_probe
              WHEN (SELECT digest FROM _schema_checksums WHERE version = NEW.version) IS NOT NEW.expected
              BEGIN
                  SELECT RAISE(ABORT, 'schema checksum mismatch for version 3');
              END;
              INSERT INTO _checksum_probe (version, expected) VALUES (3, '0000000000000000');"
            .into(),
    });
    let mismatch_fail = expect_migrate_failure(&mut app, db, checksum_mismatch);
    match mismatch_fail.error {
        DbError::MigrationFailed { version, reason } => {
            assert_eq!(version, 4);
            assert!(
                reason.contains("schema checksum mismatch for version 3"),
                "unexpected failure reason: {reason}"
            );
        }
        other => panic!("expected MigrationFailed on checksum mismatch, got {other:?}"),
    }

    assert_eq!(
        app.world()
            .get::<DbState>(db)
            .expect("DbState")
            .schema_version,
        3
    );
    let after_notes = run_query(
        &mut app,
        db,
        "after_notes",
        "SELECT id, title, body, tags, summary, archived FROM notes ORDER BY id ASC",
        Vec::new(),
    );
    let after_revisions = run_query(
        &mut app,
        db,
        "after_revisions",
        "SELECT id, note_id, revision, checksum FROM note_revisions ORDER BY id ASC",
        Vec::new(),
    );
    let after_ledger = run_query(
        &mut app,
        db,
        "after_ledger",
        "SELECT version FROM _vmux_migrations ORDER BY version ASC",
        Vec::new(),
    );
    assert_eq!(after_notes, baseline_notes);
    assert_eq!(after_revisions, baseline_revisions);
    assert_eq!(after_ledger.len(), 3);

    let corrupt_path = temp.path().join("corrupt.sqlite");
    let garbage = b"not a valid sqlite database header";
    fs::write(&corrupt_path, garbage).expect("write corrupt sqlite");
    let corrupt_db = app
        .world_mut()
        .spawn(DbLocation::File(corrupt_path.clone()))
        .id();
    let corrupt_fail = expect_migrate_failure(&mut app, corrupt_db, all_migrations());
    assert!(matches!(corrupt_fail.error, DbError::Sqlite(_)));
    assert_eq!(
        fs::read(&corrupt_path).expect("read corrupt sqlite"),
        garbage
    );
}

#[test]
fn persisted_v1_sqlite_db_migrates_directly_to_latest_with_zero_data_loss() {
    let temp = tempdir().expect("tempdir");
    let db_path = temp.path().join("legacy_v1_persisted.sqlite");

    {
        let conn = Connection::open(&db_path).expect("create legacy v1 db");
        conn.execute_batch(
            "CREATE TABLE _vmux_migrations (
                version INTEGER PRIMARY KEY,
                name TEXT NOT NULL,
                applied_at INTEGER NOT NULL
            );",
        )
        .expect("create migrations ledger");
        conn.execute_batch(V1_SQL).expect("apply v1 schema");
        conn.execute(
            "INSERT INTO _vmux_migrations (version, name, applied_at) VALUES (?1, ?2, ?3)",
            (1_i64, "v1_notes_schema", 1_700_000_000_i64),
        )
        .expect("record v1 ledger");
        conn.execute(
            "INSERT INTO notes (id, title, body) VALUES (?1, ?2, ?3)",
            (
                42_i64,
                "Legacy V1 User Record",
                "Persisted before v2 and v3 schemas existed",
            ),
        )
        .expect("insert legacy user row");
    }

    let mut app = build_app();
    let db = app.world_mut().spawn(DbLocation::File(db_path)).id();
    let migrated = run_migrate(&mut app, db, all_migrations());
    assert_eq!(migrated.version, 3);
    assert_eq!(migrated.applied, 2);
    assert_eq!(
        app.world().get::<DbState>(db).copied(),
        Some(DbState {
            schema_version: 3,
            wal_enabled: true,
            ready: true,
        })
    );

    let all_rows = run_query(
        &mut app,
        db,
        "verify_all_rows",
        "SELECT id, title, body, tags, summary, archived FROM notes ORDER BY id ASC",
        Vec::new(),
    );
    assert_eq!(all_rows.len(), 4);
    assert_eq!(
        all_rows[0].values,
        vec![
            DbValue::Integer(1),
            DbValue::Text("Bevy ECS Persistence".into()),
            DbValue::Text("Pure data oriented ECS stores canonical entities in SQLite WAL".into()),
            DbValue::Text("ecs,sqlite,wal".into()),
            DbValue::Text("Core ECS persistence guide".into()),
            DbValue::Integer(0),
        ]
    );
    assert_eq!(
        all_rows[2].values,
        vec![
            DbValue::Integer(3),
            DbValue::Text("Unicode Fixture".into()),
            DbValue::Text("Café résumé 日本語 🚀 handles UTF-8 cleanly".into()),
            DbValue::Text("utf8,i18n,unicode".into()),
            DbValue::Text("Multilingual content check".into()),
            DbValue::Integer(0),
        ]
    );
    assert_eq!(
        all_rows[3].values,
        vec![
            DbValue::Integer(42),
            DbValue::Text("Legacy V1 User Record".into()),
            DbValue::Text("Persisted before v2 and v3 schemas existed".into()),
            DbValue::Text(String::new()),
            DbValue::Text(String::new()),
            DbValue::Integer(0),
        ]
    );

    let legacy_hits = run_fts_search(&mut app, db, "legacy_fts", "notes_fts", "Persisted", 10);
    assert_eq!(legacy_hits.hits.len(), 1);
    assert_eq!(legacy_hits.hits[0].row_id, 42);

    let revision_join = run_query(
        &mut app,
        db,
        "join_revisions",
        "SELECT n.id, r.revision, r.checksum
         FROM notes n
         INNER JOIN note_revisions r ON r.note_id = n.id
         ORDER BY n.id ASC",
        Vec::new(),
    );
    assert_eq!(revision_join.len(), 3);
    assert_eq!(
        revision_join[1].values,
        vec![
            DbValue::Integer(2),
            DbValue::Integer(1),
            DbValue::Text("v2-baseline-2".into()),
        ]
    );

    let indexed_active = run_query(
        &mut app,
        db,
        "archived_index_query",
        "SELECT COUNT(*) FROM notes WHERE archived = 0",
        Vec::new(),
    );
    assert_eq!(indexed_active[0].values, vec![DbValue::Integer(4)]);

    let integrity = run_query(
        &mut app,
        db,
        "integrity_check",
        "PRAGMA integrity_check;",
        Vec::new(),
    );
    assert_eq!(integrity[0].values, vec![DbValue::Text("ok".into())]);
    assert!(app.world().resource::<RecordedEvents>().failures.is_empty());

    shutdown_db(&mut app, db);
}
