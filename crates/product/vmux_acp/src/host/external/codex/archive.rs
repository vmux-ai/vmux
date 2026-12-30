use std::collections::HashMap;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::Duration;

use vmux_contract::session::ArchiveState;
use vmux_ecs::time::{UnixEpoch, WallClock};

#[derive(Debug)]
pub(crate) struct ArchiveFailure {
    pub message: String,
    pub retryable: bool,
}

impl From<String> for ArchiveFailure {
    fn from(message: String) -> Self {
        Self {
            message,
            retryable: false,
        }
    }
}

impl From<rusqlite::Error> for ArchiveFailure {
    fn from(error: rusqlite::Error) -> Self {
        let retryable = matches!(&error, rusqlite::Error::SqliteFailure(code, _) if matches!(code.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked));
        Self {
            message: error.to_string(),
            retryable,
        }
    }
}

#[derive(Clone)]
pub(crate) struct CodexArchiveReadJob(pub(crate) PathBuf);

impl TryFrom<CodexArchiveReadJob> for Option<HashMap<String, ArchiveState>> {
    type Error = String;

    fn try_from(job: CodexArchiveReadJob) -> Result<Self, Self::Error> {
        let Some(path) = Option::<PathBuf>::try_from(StateDatabase(&job.0))? else {
            return Ok(None);
        };
        let connection = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY
                | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
                | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(|error| error.to_string())?;
        connection
            .busy_timeout(Duration::from_millis(100))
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
            let raw = if archived {
                archived_at.unwrap_or(updated_at)
            } else {
                updated_at
            };
            let timestamp = if raw == 0 || raw.abs() >= 10_000_000_000 {
                raw
            } else {
                raw.saturating_mul(1_000)
            };
            let state = if archived {
                ArchiveState::Archived(timestamp)
            } else {
                ArchiveState::Active(timestamp)
            };
            archives.insert(id, state);
        }
        Ok(Some(archives))
    }
}

#[derive(Clone)]
pub(crate) struct CodexArchiveWriteJob {
    pub(crate) root: PathBuf,
    pub(crate) sid: String,
    pub(crate) archived: bool,
}

impl TryFrom<CodexArchiveWriteJob> for ArchiveState {
    type Error = ArchiveFailure;

    fn try_from(job: CodexArchiveWriteJob) -> Result<Self, Self::Error> {
        let Some(path) =
            Option::<PathBuf>::try_from(StateDatabase(&job.root)).map_err(ArchiveFailure::from)?
        else {
            return Err(ArchiveFailure::from(
                "Codex state database is unavailable".to_string(),
            ));
        };
        let connection = rusqlite::Connection::open_with_flags(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
                | rusqlite::OpenFlags::SQLITE_OPEN_NO_MUTEX
                | rusqlite::OpenFlags::SQLITE_OPEN_NOFOLLOW,
        )
        .map_err(ArchiveFailure::from)?;
        connection
            .busy_timeout(Duration::from_millis(500))
            .map_err(ArchiveFailure::from)?;
        let now = UnixEpoch::from(WallClock).secs;
        let archived_at = job.archived.then_some(now);
        let changed = connection
            .execute(
                "UPDATE threads SET archived = ?1, archived_at = ?2, updated_at = ?3 WHERE id = ?4",
                rusqlite::params![job.archived, archived_at, now, job.sid],
            )
            .map_err(ArchiveFailure::from)?;
        if changed != 1 {
            return Err(ArchiveFailure::from(format!(
                "Codex session not found: {}",
                job.sid
            )));
        }
        let now = if now == 0 || now.abs() >= 10_000_000_000 {
            now
        } else {
            now.saturating_mul(1_000)
        };
        Ok(if job.archived {
            ArchiveState::Archived(now)
        } else {
            ArchiveState::Active(now)
        })
    }
}

struct StateDatabase<'a>(&'a Path);

impl TryFrom<StateDatabase<'_>> for Option<PathBuf> {
    type Error = String;

    fn try_from(database: StateDatabase<'_>) -> Result<Self, Self::Error> {
        let entries = match database.0.read_dir() {
            Ok(entries) => entries,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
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
        let root = database
            .0
            .canonicalize()
            .map_err(|error| error.to_string())?;
        let path = path.canonicalize().map_err(|error| error.to_string())?;
        if path.parent() != Some(root.as_path()) {
            return Err("Codex state database escaped its root".to_string());
        }
        Ok(Some(path))
    }
}
