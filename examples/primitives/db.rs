use std::thread;
use std::time::{Duration, Instant};

use bevy_ecs::prelude::*;
use vmux_sdk::db::{
    DbExecuteCompleted, DbExecuteRequest, DbFailed, DbFtsSearchCompleted, DbFtsSearchRequest,
    DbMigrateRequest, DbMigration, DbMigrationCompleted, DbParam, DbQueryCompleted, DbQueryRequest,
};
use vmux_sdk::ecs::{Shutdown, ShutdownBarrier, ShutdownComplete};
use vmux_sdk::prelude::*;

#[derive(Resource, Default)]
struct ExampleStage {
    migrated: bool,
    inserted: bool,
    queried: bool,
    searched: bool,
    failed: Option<String>,
}

fn on_migrated(
    mut reader: MessageReader<DbMigrationCompleted>,
    mut stage: ResMut<ExampleStage>,
    mut execute: MessageWriter<DbExecuteRequest>,
) {
    for event in reader.read() {
        println!(
            "Migrated db {:?} to schema v{} ({} applied)",
            event.db, event.version, event.applied
        );
        stage.migrated = true;
        execute.write(DbExecuteRequest {
            db: event.db,
            tag: "seed_docs".into(),
            sql: "INSERT INTO docs_fts(rowid, title, body) VALUES (?1, ?2, ?3)".into(),
            params: vec![
                DbParam::Integer(1),
                DbParam::Text("Vmux ECS Database".into()),
                DbParam::Text("Async WAL SQLite with versioned migrations and FTS5 search".into()),
            ],
        });
    }
}

fn on_executed(
    mut reader: MessageReader<DbExecuteCompleted>,
    mut stage: ResMut<ExampleStage>,
    mut query: MessageWriter<DbQueryRequest>,
    mut search: MessageWriter<DbFtsSearchRequest>,
) {
    for event in reader.read() {
        println!("Executed {} ({} rows)", event.tag, event.rows_affected);
        stage.inserted = true;
        query.write(DbQueryRequest {
            db: event.db,
            tag: "count_docs".into(),
            sql: "SELECT COUNT(*) AS total FROM docs_fts".into(),
            params: Vec::new(),
        });
        search.write(DbFtsSearchRequest {
            db: event.db,
            tag: "search_fts5".into(),
            table: "docs_fts".into(),
            query: "SQLite*".into(),
            limit: 5,
        });
    }
}

fn on_queried(mut reader: MessageReader<DbQueryCompleted>, mut stage: ResMut<ExampleStage>) {
    for event in reader.read() {
        println!(
            "Query {} returned {} row(s): {:?}",
            event.tag,
            event.rows.len(),
            event.rows
        );
        stage.queried = true;
    }
}

fn on_searched(mut reader: MessageReader<DbFtsSearchCompleted>, mut stage: ResMut<ExampleStage>) {
    for event in reader.read() {
        println!(
            "FTS5 {} matched {} hit(s): {:?}",
            event.tag,
            event.hits.len(),
            event.hits
        );
        stage.searched = true;
    }
}

fn on_failed(mut reader: MessageReader<DbFailed>, mut stage: ResMut<ExampleStage>) {
    for event in reader.read() {
        stage.failed = Some(format!("{}: {}", event.tag, event.error));
    }
}

fn main() {
    let temp = tempfile::tempdir().expect("create temp dir for db example");
    let db_path = temp.path().join("example.sqlite");

    let mut app = App::new();
    app.init_resource::<ExampleStage>()
        .add_plugins((MinimalPlugins, DbPlugin))
        .add_systems(
            Update,
            (on_migrated, on_executed, on_queried, on_searched, on_failed),
        );

    let db = app.world_mut().spawn(DbLocation::File(db_path)).id();
    app.world_mut().write_message(DbMigrateRequest {
        db,
        migrations: vec![DbMigration {
            version: 1,
            name: "create_docs_fts".into(),
            sql: "CREATE VIRTUAL TABLE docs_fts USING fts5(title, body);".into(),
        }],
    });

    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        let stage = app.world().resource::<ExampleStage>();
        if let Some(error) = &stage.failed {
            panic!("db example failed: {error}");
        }
        if stage.migrated && stage.inserted && stage.queried && stage.searched {
            break;
        }
        assert!(Instant::now() < deadline, "timed out in db example");
        thread::sleep(Duration::from_millis(2));
    }

    let state = app.world().get::<DbState>(db).copied().expect("DbState");
    println!(
        "DbState: schema_version={}, wal_enabled={}, ready={}",
        state.schema_version, state.wal_enabled, state.ready
    );

    app.world_mut().run_schedule(Shutdown);
    let shutdown_deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get::<ShutdownBarrier>(db).is_some() {
        app.update();
        assert!(
            Instant::now() < shutdown_deadline,
            "timed out draining WAL checkpoint"
        );
        thread::sleep(Duration::from_millis(2));
    }
    app.world_mut().run_schedule(ShutdownComplete);
    println!("WAL checkpoint drained cleanly.");
}
