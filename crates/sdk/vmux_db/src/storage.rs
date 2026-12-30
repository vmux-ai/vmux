use std::path::PathBuf;

use crate::model::Location;

pub(crate) use backup::SqliteBackup;
pub(crate) use connection::{DbMemoryAnchor, OpenedConnection, SqliteConnection};
pub(crate) use execute::{SqlValue, SqliteExecute, SqliteQuery};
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

impl From<&Location> for SqliteTarget {
    fn from(location: &Location) -> Self {
        match location {
            Location::File(path) => Self::File(path.clone()),
            Location::Memory(name) => Self::Memory(name.clone()),
        }
    }
}
