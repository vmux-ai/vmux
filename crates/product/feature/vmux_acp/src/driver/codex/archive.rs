use std::collections::HashMap;
use std::path::PathBuf;

use chrono::Utc;
use rusqlite::{Connection, OpenFlags};
use vmux_session::ArchiveState;

use super::{ArchiveFailure, Reader};
use crate::driver::fs::ExternalFsIo;

impl Reader {
    pub(crate) fn archives(&self) -> Result<Option<HashMap<String, ArchiveState>>, String> {
        let Some(path) = self.state_database()? else {
            return Ok(None);
        };
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_ONLY
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|error| error.to_string())?;
        connection
            .busy_timeout(std::time::Duration::from_millis(100))
            .map_err(|error| error.to_string())?;
        let mut statement =
            match connection.prepare("SELECT id, archived, archived_at, updated_at FROM threads") {
                Ok(statement) => statement,
                Err(_) => return Ok(None),
            };
        let rows = statement
            .query_map([], |row| {
                let id = row.get::<_, String>(0)?;
                let archived = row.get::<_, bool>(1)?;
                let archived_at = row.get::<_, Option<i64>>(2)?;
                let updated_at = row.get::<_, i64>(3)?;
                Ok((id, archived, archived_at, updated_at))
            })
            .map_err(|error| error.to_string())?;
        let mut archives = HashMap::new();
        for row in rows {
            let (id, archived, archived_at, updated_at) = row.map_err(|error| error.to_string())?;
            let state = if archived {
                ArchiveState::Archived(Self::milliseconds(archived_at.unwrap_or(updated_at)))
            } else {
                ArchiveState::Active(Self::milliseconds(updated_at))
            };
            archives.insert(id, state);
        }
        Ok(Some(archives))
    }

    pub(crate) fn set_archive(
        &self,
        sid: &str,
        archived: bool,
    ) -> Result<ArchiveState, ArchiveFailure> {
        let Some(path) = self.state_database().map_err(ArchiveFailure::fatal)? else {
            return Err(ArchiveFailure::fatal(
                "Codex state database is unavailable".to_string(),
            ));
        };
        let connection = Connection::open_with_flags(
            path,
            OpenFlags::SQLITE_OPEN_READ_WRITE
                | OpenFlags::SQLITE_OPEN_NO_MUTEX
                | OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(ArchiveFailure::sqlite)?;
        connection
            .busy_timeout(std::time::Duration::from_millis(500))
            .map_err(ArchiveFailure::sqlite)?;
        let now = Utc::now().timestamp();
        let archived_at = archived.then_some(now);
        let changed = connection
            .execute(
                "UPDATE threads SET archived = ?1, archived_at = ?2, updated_at = ?3 WHERE id = ?4",
                rusqlite::params![archived, archived_at, now, sid],
            )
            .map_err(ArchiveFailure::sqlite)?;
        if changed != 1 {
            return Err(ArchiveFailure::fatal(format!(
                "Codex session not found: {sid}"
            )));
        }
        let now = Self::milliseconds(now);
        Ok(if archived {
            ArchiveState::Archived(now)
        } else {
            ArchiveState::Active(now)
        })
    }

    fn state_database(&self) -> Result<Option<PathBuf>, String> {
        let entries = match ExternalFsIo::read_dir(&self.root) {
            Ok(entries) => entries,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let mut selected = None::<(u32, PathBuf)>;
        for entry in entries {
            let entry = entry.map_err(|error| error.to_string())?;
            let kind = entry.file_type().map_err(|error| error.to_string())?;
            if !kind.is_file() || kind.is_symlink() {
                continue;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let Some(version) = name
                .strip_prefix("state_")
                .and_then(|name| name.strip_suffix(".sqlite"))
                .and_then(|version| version.parse::<u32>().ok())
            else {
                continue;
            };
            if selected
                .as_ref()
                .is_none_or(|(current, _)| version > *current)
            {
                selected = Some((version, entry.path()));
            }
        }
        let Some((_, path)) = selected else {
            return Ok(None);
        };
        let root = self
            .root
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let path = path.canonicalize().map_err(|error| error.to_string())?;
        if path.parent() != Some(root.as_path()) {
            return Err("Codex state database escaped its root".to_string());
        }
        Ok(Some(path))
    }

    fn milliseconds(value: i64) -> i64 {
        if value == 0 || value.abs() >= 10_000_000_000 {
            value
        } else {
            value.saturating_mul(1_000)
        }
    }
}
