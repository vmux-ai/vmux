use std::path::PathBuf;

use crate::model::DbLocation;

pub(crate) use backup::SqliteBackup;
pub(crate) use connection::{DbMemoryAnchor, SqliteConnection};
pub(crate) use execute::{SqlValue, SqliteExecutor};
pub(crate) use fts::SqliteFts;
pub(crate) use migrate::SqliteMigrator;
pub(crate) use transaction::SqliteTransaction;

mod backup;
mod connection;
mod execute;
mod fts;
mod migrate;
mod transaction;

#[derive(Clone, Debug)]
pub(crate) enum SqliteTarget {
    File(PathBuf),
    Memory(String),
}

impl From<&DbLocation> for SqliteTarget {
    fn from(location: &DbLocation) -> Self {
        match location {
            DbLocation::File(path) => Self::File(path.clone()),
            DbLocation::Memory(name) => Self::Memory(name.clone()),
        }
    }
}
