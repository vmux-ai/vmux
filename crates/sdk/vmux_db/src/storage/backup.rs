use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::params;

use crate::model::{DbError, Outcome};
use crate::storage::{OpenedConnection, SqliteConnection, SqliteTarget};

pub(crate) struct SqliteBackup {
    pub(crate) target: SqliteTarget,
    pub(crate) destination: PathBuf,
}

impl TryFrom<SqliteBackup> for Outcome {
    type Error = DbError;

    fn try_from(request: SqliteBackup) -> Result<Self, Self::Error> {
        let destination = request.destination;
        if destination.as_os_str().is_empty() {
            return Err(DbError::InvalidQuery(
                "backup destination path must not be empty".to_string(),
            ));
        }
        let Some(file_name) = destination.file_name().and_then(|name| name.to_str()) else {
            return Err(DbError::InvalidQuery(format!(
                "backup destination must have a valid UTF-8 file name: {}",
                destination.display()
            )));
        };
        if destination.exists() {
            return Err(DbError::InvalidQuery(format!(
                "backup destination already exists: {}",
                destination.display()
            )));
        }
        let parent_dir = match destination.parent() {
            Some(parent) if !parent.as_os_str().is_empty() => {
                fs::create_dir_all(parent).map_err(|error| DbError::Sqlite(error.to_string()))?;
                parent
            }
            _ => Path::new("."),
        };
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let temp_name = format!(".{file_name}.{}.{nanos}.tmp", std::process::id());
        let temp_path = parent_dir.join(temp_name);
        let Some(temp_str) = temp_path.to_str() else {
            return Err(DbError::InvalidQuery(format!(
                "backup temporary path is not valid UTF-8: {}",
                temp_path.display()
            )));
        };
        let OpenedConnection { conn, wal_enabled } =
            OpenedConnection::try_from(SqliteConnection(request.target))?;
        if let Err(error) = conn.execute("VACUUM INTO ?1", params![temp_str]) {
            let _ = fs::remove_file(&temp_path);
            return Err(DbError::Sqlite(error.to_string()));
        }
        if let Err(error) = fs::rename(&temp_path, &destination) {
            let _ = fs::remove_file(&temp_path);
            return Err(DbError::Sqlite(error.to_string()));
        }
        let byte_len = fs::metadata(&destination)
            .map_err(|error| DbError::Sqlite(error.to_string()))?
            .len();
        Ok(Outcome::Backup {
            destination,
            byte_len,
            wal_enabled,
        })
    }
}
