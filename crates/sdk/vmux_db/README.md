# `vmux_db`

Async WAL SQLite, versioned transactional migrations, and FTS5 full-text search for pure Data-Oriented Bevy ECS.

Part of [`vmux_sdk`](https://crates.io/crates/vmux_sdk) (`MIT OR Apache-2.0`). Each database is an ECS entity carrying `DbLocation` (`File` or `Memory`) and `DbState`; migrations, SQL execution, queries, FTS5 searches, and graceful shutdown WAL checkpoints run asynchronously on `vmux_ecs::IoTask` without blocking the frame loop.

## Quickstart

```rust
use bevy_app::{App, Startup, Update};
use bevy_ecs::prelude::{Commands, MessageReader, MessageWriter};
use vmux_db::{
    DbLocation, DbMigrateRequest, DbMigration, DbMigrationCompleted, DbPlugin,
};

fn main() {
    let mut app = App::new();
    app.add_plugins(DbPlugin)
        .add_systems(Startup, open_db)
        .add_systems(Update, on_migrated);
    app.update();
}

fn open_db(mut commands: Commands, mut migrate: MessageWriter<DbMigrateRequest>) {
    let db = commands.spawn(DbLocation::Memory("docs".into())).id();
    migrate.write(DbMigrateRequest {
        db,
        migrations: vec![DbMigration {
            version: 1,
            name: "create_docs_fts".into(),
            sql: "CREATE VIRTUAL TABLE docs_fts USING fts5(title, body);".into(),
        }],
    });
}

fn on_migrated(mut completed: MessageReader<DbMigrationCompleted>) {
    for event in completed.read() {
        let _ = (event.db, event.version, event.applied);
    }
}
```

## Cargo Features

| Feature | Default | Description |
| --- | --- | --- |
| *(none)* | — | Ships with WAL SQLite, migrations, FTS5 search, and shutdown checkpointing enabled by default |

When consuming through [`vmux_sdk`](https://crates.io/crates/vmux_sdk), enable the `db` feature flag (`vmux_sdk::db`).

## Core ECS Surface

- **Plugin**: `DbPlugin` (registers `ShutdownPlugin` and `IoTaskPlugin` pipelines).
- **System sets**: `DbSet::{Prepare, Admit, Dispatch, Collect}`.
- **Components**: `DbLocation` (`File(PathBuf)` / `Memory(String)`), `DbState`, `DbOperation`, `DbOutcome`.
- **Request messages**: `DbMigrateRequest`, `DbExecuteRequest`, `DbQueryRequest`, `DbFtsSearchRequest`.
- **Outcome messages**: `DbMigrationCompleted`, `DbExecuteCompleted`, `DbQueryCompleted`, `DbFtsSearchCompleted`, `DbFailed`.
- **Data & error types**: `DbMigration`, `DbParam`, `DbValue`, `DbRow`, `DbFtsHit`, `DbOperationKind`, `DbError`.

## Documentation

- [Framework overview](https://vmux.ai/docs/framework) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework.md))
- [Crates, features, and macros reference](https://vmux.ai/docs/framework-reference) ([source](https://github.com/vmux-ai/vmux/blob/main/docs/dx/framework/framework-reference.md))

## License

Dual-licensed under `MIT OR Apache-2.0`.
