use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, TransactionBehavior, params};
use vmux_ecs::record::{Receipt, Record};
use vmux_job::BlockingCancellation;

use crate::{Commit, DirectoryObservation, Loaded, WriteFailure, WriteRequest};

pub(crate) struct Database;

impl Database {
    const SCHEMA_BIT: u32 = 1;

    fn connect(data: &Path) -> Result<Connection, String> {
        if BlockingCancellation::canceled() {
            return Err("account IO canceled".into());
        }
        std::fs::create_dir_all(data).map_err(|error| error.to_string())?;
        let mut connection =
            Connection::open(data.join("accounts.sqlite")).map_err(|error| error.to_string())?;
        connection
            .busy_timeout(Duration::from_millis(500))
            .map_err(|error| error.to_string())?;
        connection
            .execute_batch("pragma foreign_keys = on; pragma synchronous = normal;")
            .map_err(|error| error.to_string())?;
        let version: u32 = connection
            .query_row("pragma user_version", [], |row| row.get(0))
            .map_err(|error| error.to_string())?;
        if version & Self::SCHEMA_BIT == 0 {
            connection
                .execute_batch("pragma journal_mode = wal;")
                .map_err(|error| error.to_string())?;
            let transaction = connection
                .transaction_with_behavior(TransactionBehavior::Immediate)
                .map_err(|error| error.to_string())?;
            let current: u32 = transaction
                .query_row("pragma user_version", [], |row| row.get(0))
                .map_err(|error| error.to_string())?;
            if current & Self::SCHEMA_BIT == 0 {
                let next = current | Self::SCHEMA_BIT;
                transaction
                    .execute_batch(&format!(
                        "create table if not exists store_meta (id integer primary key check (id = 1), generation integer not null check (generation >= 0));
                         insert or ignore into store_meta values (1, 0);
                         create table if not exists records (id text primary key, value text not null);
                         create table if not exists operations (id text primary key, intent text not null, generation integer not null, receipt text not null);
                         pragma user_version = {next};",
                    ))
                    .map_err(|error| error.to_string())?;
            }
            transaction.commit().map_err(|error| error.to_string())?;
        }
        Ok(connection)
    }

    pub(crate) fn read(data: &Path) -> Result<Loaded, String> {
        let mut connection = Self::connect(data)?;
        let transaction = connection
            .transaction()
            .map_err(|error| error.to_string())?;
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
        let entries = match std::fs::read_dir(data.join("profiles")) {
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
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::custom_flags(
            &mut options,
            libc::O_NOFOLLOW | libc::O_NONBLOCK,
        );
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

    fn replay_operation(
        transaction: &rusqlite::Transaction<'_>,
        request: &WriteRequest,
    ) -> Result<Option<Commit>, WriteFailure> {
        let previous = transaction
            .query_row(
                "select intent, generation, receipt from operations where id = ?1",
                [request.operation_id.to_string()],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, u64>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        let Some((intent, generation, value)) = previous else {
            return Ok(None);
        };
        if intent != request.intent {
            return Err(WriteFailure::Conflict);
        }
        let receipt: Receipt = serde_json::from_str(&value)
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        Ok(Some(Commit {
            generation,
            receipt,
            replayed: true,
        }))
    }

    fn encode_records(
        request: &WriteRequest,
    ) -> Result<(Vec<(String, String)>, Receipt), WriteFailure> {
        let mut encoded = Vec::new();
        let mut receipt = None;
        let mut bytes = 0usize;
        if request.records.len() > 4096 || request.operation_id.is_nil() {
            return Err(WriteFailure::Storage("invalid account write".into()));
        }
        for record in &request.records {
            if !record.is_valid() {
                return Err(WriteFailure::Storage("invalid account record".into()));
            }
            let value = serde_json::to_string(record)
                .map_err(|error| WriteFailure::Storage(error.to_string()))?;
            bytes += value.len();
            if bytes > 16 * 1024 * 1024 {
                return Err(WriteFailure::Storage("account records exceed limit".into()));
            }
            if record.id == request.target_id {
                receipt = Some(Receipt {
                    operation_id: request.operation_id,
                    entity_id: record.id,
                    revision: record.revision,
                });
            }
            encoded.push((record.id.to_string(), value));
        }
        let receipt = receipt
            .ok_or_else(|| WriteFailure::Storage("account write target is missing".into()))?;
        Ok((encoded, receipt))
    }

    pub(crate) fn write(data: &Path, request: &WriteRequest) -> Result<Commit, WriteFailure> {
        let mut connection = Self::connect(data).map_err(WriteFailure::Storage)?;
        #[cfg(feature = "profile-sync")]
        crate::driver::sync_store::Store::schema(&connection).map_err(WriteFailure::Storage)?;
        let transaction = connection
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        if let Some(replayed) = Self::replay_operation(&transaction, request)? {
            return Ok(replayed);
        }
        let current = transaction
            .query_row(
                "select generation from store_meta where id = 1",
                [],
                |row| row.get::<_, u64>(0),
            )
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        if current != request.generation {
            return Err(WriteFailure::Conflict);
        }
        let generation = current
            .checked_add(1)
            .filter(|value| *value <= i64::MAX as u64)
            .ok_or_else(|| WriteFailure::Storage("account store generation exhausted".into()))?;
        let (encoded, receipt) = Self::encode_records(request)?;
        let mut directory = match &request.directory {
            Some(id) => NewDirectory::create(data, id, request.exclusive)?,
            None => NewDirectory { created: None },
        };
        transaction
            .execute("delete from records", [])
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        for (id, value) in encoded {
            if BlockingCancellation::canceled() {
                return Err(WriteFailure::Storage("account IO canceled".into()));
            }
            transaction
                .execute(
                    "insert into records (id, value) values (?1, ?2)",
                    params![id, value],
                )
                .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        }
        let value = serde_json::to_string(&receipt)
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        transaction
            .execute(
                "insert into operations (id, intent, generation, receipt) values (?1, ?2, ?3, ?4)",
                params![
                    request.operation_id.to_string(),
                    request.intent,
                    generation,
                    value
                ],
            )
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        transaction
            .execute(
                "update store_meta set generation = ?1 where id = 1",
                [generation],
            )
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        if BlockingCancellation::canceled() {
            return Err(WriteFailure::Storage("account IO canceled".into()));
        }
        #[cfg(feature = "profile-sync")]
        if let Some(outbound) = &request.outbound {
            crate::driver::sync_store::Store::enqueue(&transaction, outbound)
                .map_err(WriteFailure::Storage)?;
        }
        #[cfg(feature = "profile-sync")]
        if let (Some(scope), Some(change)) = (&request.scope, &request.checkpoint) {
            crate::driver::sync_store::Store::apply_checkpoint(
                &transaction,
                &scope.origin,
                request.target_id,
                receipt.revision,
                change,
            )
            .map_err(WriteFailure::Storage)?;
        }
        transaction
            .commit()
            .map_err(|error| WriteFailure::Storage(error.to_string()))?;
        directory.created = None;
        Ok(Commit {
            generation,
            receipt,
            replayed: false,
        })
    }
}

struct NewDirectory {
    created: Option<PathBuf>,
}

impl NewDirectory {
    fn create(data: &Path, id: &str, exclusive: bool) -> Result<Self, WriteFailure> {
        if id.is_empty()
            || !id.chars().all(|character| {
                character.is_ascii_alphanumeric() || character == '-' || character == '_'
            })
        {
            return Err(WriteFailure::Storage(
                "invalid profile directory identity".into(),
            ));
        }
        if BlockingCancellation::canceled() {
            return Err(WriteFailure::Storage("account IO canceled".into()));
        }
        let root = data.join("profiles");
        std::fs::create_dir_all(&root).map_err(|error| WriteFailure::Storage(error.to_string()))?;
        let path = root.join(id);
        match std::fs::create_dir(&path) {
            Ok(()) => Ok(Self {
                created: Some(path),
            }),
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists && !exclusive => {
                let metadata = path
                    .symlink_metadata()
                    .map_err(|error| WriteFailure::Storage(error.to_string()))?;
                if metadata.is_dir() && !metadata.file_type().is_symlink() {
                    Ok(Self { created: None })
                } else {
                    Err(WriteFailure::Storage("invalid profile directory".into()))
                }
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                Err(WriteFailure::Conflict)
            }
            Err(error) => Err(WriteFailure::Storage(error.to_string())),
        }
    }
}

impl Drop for NewDirectory {
    fn drop(&mut self) {
        if let Some(path) = &self.created {
            let _ = std::fs::remove_dir(path);
        }
    }
}
