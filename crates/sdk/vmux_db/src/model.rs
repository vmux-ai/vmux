use std::path::PathBuf;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use thiserror::Error;

#[derive(Component, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[require(DbState)]
pub enum DbLocation {
    File(PathBuf),
    Memory(String),
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbState {
    pub schema_version: u32,
    pub wal_enabled: bool,
    pub ready: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DbMigration {
    pub version: u32,
    pub name: String,
    pub sql: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DbParam {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum DbValue {
    Null,
    Integer(i64),
    Real(f64),
    Text(String),
    Blob(Vec<u8>),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DbRow {
    pub columns: Vec<String>,
    pub values: Vec<DbValue>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DbFtsHit {
    pub row_id: i64,
    pub rank: f64,
    pub fields: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Statement {
    pub sql: String,
    pub params: Vec<DbParam>,
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(String),
    #[error("migration {version} failed: {reason}")]
    MigrationFailed { version: u32, reason: String },
    #[error("invalid migration order: versions must be strictly ascending and greater than zero")]
    InvalidMigrationOrder,
    #[error("database entity {0:?} not found")]
    DbNotFound(Entity),
    #[error("invalid query: {0}")]
    InvalidQuery(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DbOperationKind {
    Migrate,
    Execute,
    Query,
    FtsSearch,
    Transaction,
    Backup,
    Checkpoint,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct DbOperation {
    pub tag: String,
    pub kind: DbOperationKind,
}

#[derive(Component, Clone, Debug, PartialEq)]
#[component(storage = "SparseSet")]
pub enum DbOutcome {
    Migrated {
        version: u32,
        applied: usize,
        wal_enabled: bool,
    },
    Executed {
        rows_affected: usize,
        wal_enabled: bool,
    },
    Queried {
        rows: Vec<DbRow>,
        wal_enabled: bool,
    },
    FtsSearched {
        hits: Vec<DbFtsHit>,
        wal_enabled: bool,
    },
    Transaction {
        total_rows_affected: usize,
        wal_enabled: bool,
    },
    Backup {
        destination: PathBuf,
        byte_len: u64,
        wal_enabled: bool,
    },
    Checkpointed,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DbMigrateRequest {
    pub db: Entity,
    pub migrations: Vec<DbMigration>,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct DbExecuteRequest {
    pub db: Entity,
    pub tag: String,
    pub sql: String,
    pub params: Vec<DbParam>,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct DbQueryRequest {
    pub db: Entity,
    pub tag: String,
    pub sql: String,
    pub params: Vec<DbParam>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DbFtsSearchRequest {
    pub db: Entity,
    pub tag: String,
    pub table: String,
    pub query: String,
    pub limit: usize,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct TransactionRequest {
    pub db: Entity,
    pub tag: String,
    pub statements: Vec<Statement>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct BackupRequest {
    pub db: Entity,
    pub tag: String,
    pub destination: PathBuf,
}

#[derive(Message, Clone, Copy, Debug, PartialEq, Eq)]
pub struct DbMigrationCompleted {
    pub db: Entity,
    pub version: u32,
    pub applied: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DbExecuteCompleted {
    pub db: Entity,
    pub tag: String,
    pub rows_affected: usize,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct DbQueryCompleted {
    pub db: Entity,
    pub tag: String,
    pub rows: Vec<DbRow>,
}

#[derive(Message, Clone, Debug, PartialEq)]
pub struct DbFtsSearchCompleted {
    pub db: Entity,
    pub tag: String,
    pub hits: Vec<DbFtsHit>,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct TransactionCompleted {
    pub db: Entity,
    pub tag: String,
    pub total_rows_affected: usize,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct BackupCompleted {
    pub db: Entity,
    pub tag: String,
    pub destination: PathBuf,
    pub byte_len: u64,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DbFailed {
    pub db: Entity,
    pub tag: String,
    pub error: DbError,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct PendingMigrate {
    pub(crate) migrations: Vec<DbMigration>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct PendingExecute {
    pub(crate) sql: String,
    pub(crate) params: Vec<DbParam>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct PendingQuery {
    pub(crate) sql: String,
    pub(crate) params: Vec<DbParam>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct PendingFtsSearch {
    pub(crate) table: String,
    pub(crate) query: String,
    pub(crate) limit: usize,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct PendingTransaction {
    pub(crate) statements: Vec<Statement>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct PendingBackup {
    pub(crate) destination: PathBuf,
}
