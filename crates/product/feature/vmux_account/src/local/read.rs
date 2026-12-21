use std::path::{Path, PathBuf};

use rusqlite::Connection;
use vmux_ecs::record::Record;
use vmux_job::{BlockingCancellation, Job};

use super::db::AccountDb;
use crate::platform::{AccountPlatform, Host};
use crate::{DirectoryObservation, Loaded};

#[derive(Clone)]
pub(super) struct ReadJob {
    pub(super) data: PathBuf,
}

impl Job for ReadJob {
    type Output = Result<Loaded, String>;

    fn run(self) -> Self::Output {
        if BlockingCancellation::canceled() {
            return Err("account IO canceled".into());
        }
        std::fs::create_dir_all(&self.data).map_err(|error| error.to_string())?;
        let mut db = AccountDb(
            Connection::open(self.data.join("accounts.sqlite"))
                .map_err(|error| error.to_string())?,
        );
        db.ensure_schema()?;
        let transaction = db.0.transaction().map_err(|error| error.to_string())?;
        let generation = transaction
            .query_row(
                "select generation from store_meta where id = 1",
                [],
                |row| row.get::<_, u64>(0),
            )
            .map_err(|error| error.to_string())?;
        let mut statement = transaction
            .prepare("select value from records order by id")
            .map_err(|error| error.to_string())?;
        let mut rows = statement.query([]).map_err(|error| error.to_string())?;
        let mut records = Vec::new();
        let mut bytes = 0usize;
        while let Some(row) = rows.next().map_err(|error| error.to_string())? {
            if BlockingCancellation::canceled() {
                return Err("account IO canceled".into());
            }
            let value: String = row.get(0).map_err(|error| error.to_string())?;
            bytes = bytes
                .checked_add(value.len())
                .ok_or("account records exceed limit")?;
            if bytes > 16 * 1024 * 1024 || records.len() >= 4096 {
                return Err("account records exceed limit".into());
            }
            records
                .push(serde_json::from_str::<Record>(&value).map_err(|error| error.to_string())?);
        }
        drop(rows);
        drop(statement);
        transaction.commit().map_err(|error| error.to_string())?;
        let mut directories = Vec::new();
        let entries = match std::fs::read_dir(self.data.join("profiles")) {
            Ok(entries) => Some(entries),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(error) => return Err(error.to_string()),
        };
        if let Some(entries) = entries {
            for entry in entries {
                if BlockingCancellation::canceled() {
                    return Err("account IO canceled".into());
                }
                let entry = entry.map_err(|error| error.to_string())?;
                if !entry
                    .file_type()
                    .map_err(|error| error.to_string())?
                    .is_dir()
                {
                    continue;
                }
                if directories.len() >= 4096 {
                    return Err("profile directory count exceeds limit".into());
                }
                let Ok(id) = entry.file_name().into_string() else {
                    continue;
                };
                if id.starts_with('.') || vmux_profile::Profile::named(&id).id() != id {
                    continue;
                }
                let path = entry.path().join("display_name");
                let name = Self::read_legacy_display_name(&path)?;
                directories.push(DirectoryObservation { id, name });
            }
        }
        Ok(Loaded {
            generation,
            records,
            directories,
        })
    }
}

impl ReadJob {
    fn read_legacy_display_name(path: &Path) -> Result<Option<String>, String> {
        const MAX_DISPLAY_NAME_BYTES: u64 = 8192;
        let metadata = match std::fs::symlink_metadata(path) {
            Ok(metadata) => metadata,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        if !metadata.is_file()
            || metadata.file_type().is_symlink()
            || metadata.len() > MAX_DISPLAY_NAME_BYTES
        {
            return Err("invalid legacy profile name file".into());
        }
        let mut options = std::fs::OpenOptions::new();
        options.read(true);
        Host::apply_regular_read_flags(&mut options);
        let file = match options.open(path) {
            Ok(file) => file,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.to_string()),
        };
        let opened = file.metadata().map_err(|error| error.to_string())?;
        if !opened.file_type().is_file() || opened.len() > MAX_DISPLAY_NAME_BYTES {
            return Err("invalid legacy profile name file".into());
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        std::io::Read::read_to_end(
            &mut std::io::Read::take(file, MAX_DISPLAY_NAME_BYTES + 1),
            &mut bytes,
        )
        .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > MAX_DISPLAY_NAME_BYTES {
            return Err("invalid legacy profile name file".into());
        }
        String::from_utf8(bytes)
            .map(Some)
            .map_err(|error| error.to_string())
    }
}
