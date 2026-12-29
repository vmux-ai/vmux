use std::error::Error;
use std::fmt;
use std::marker::PhantomData;
use std::path::PathBuf;
use std::time::Duration;

use bevy_ecs::change_detection::Tick;
use bevy_ecs::prelude::*;
use vmux_time::BackoffPolicy;

use crate::storage::{
    DocumentLoadSpec, DocumentReadOutcome, DocumentWriteOutcome, DocumentWriteSpec,
};
use crate::ticket::StoreTicket;

#[vmux_macro::system_set]
pub enum DocumentStoreSet {
    Collect,
    Sync,
    Dispatch,
    Track,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DocumentFormat {
    #[default]
    Ron,
    Json,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DocumentWriteMode {
    #[default]
    Default,
    Private,
    Mode(u32),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DocumentStorePhase {
    #[default]
    Idle,
    Loading,
    Ready,
    Failed,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DocumentStoreError {
    DuplicateOwner,
    StaleTicket,
    Io(String),
    Decode(String),
    Encode(String),
    UnsupportedVersion { found: u32, expected: u32 },
    Migration(String),
    BackupFailed(String),
}

impl fmt::Display for DocumentStoreError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateOwner => formatter.write_str("document store path has multiple owners"),
            Self::StaleTicket => formatter.write_str("document store ticket is stale"),
            Self::Io(message) => write!(formatter, "document I/O failed: {message}"),
            Self::Decode(message) => write!(formatter, "document decode failed: {message}"),
            Self::Encode(message) => write!(formatter, "document encode failed: {message}"),
            Self::UnsupportedVersion { found, expected } => {
                write!(
                    formatter,
                    "unsupported document schema version {found} (expected {expected})"
                )
            }
            Self::Migration(message) => write!(formatter, "document migration failed: {message}"),
            Self::BackupFailed(message) => {
                write!(formatter, "corrupt document backup failed: {message}")
            }
        }
    }
}

impl Error for DocumentStoreError {}

#[derive(Component)]
pub struct DocumentStoreConfig<T> {
    pub path: Option<PathBuf>,
    pub format: DocumentFormat,
    pub pretty: bool,
    pub trailing_newline: bool,
    pub schema_version: Option<u32>,
    pub debounce: Duration,
    pub periodic: Option<Duration>,
    pub retry: BackoffPolicy,
    pub max_bytes: u64,
    pub write_mode: DocumentWriteMode,
    pub recover_corrupt: bool,
    pub paused: bool,
    pub skip_unchanged_writes: bool,
    pub auto_load: bool,
    pub auto_save_on_change: bool,
    pub marker: PhantomData<fn() -> T>,
}

impl<T> Default for DocumentStoreConfig<T> {
    fn default() -> Self {
        Self {
            path: None,
            format: DocumentFormat::Ron,
            pretty: true,
            trailing_newline: true,
            schema_version: None,
            debounce: Duration::from_millis(500),
            periodic: Some(Duration::from_secs(60)),
            retry: BackoffPolicy::exponential(Duration::from_secs(1), Duration::from_secs(60)),
            max_bytes: 4 * 1024 * 1024,
            write_mode: DocumentWriteMode::Default,
            recover_corrupt: true,
            paused: false,
            skip_unchanged_writes: false,
            auto_load: true,
            auto_save_on_change: true,
            marker: PhantomData,
        }
    }
}

impl<T> Clone for DocumentStoreConfig<T> {
    fn clone(&self) -> Self {
        Self {
            path: self.path.clone(),
            format: self.format,
            pretty: self.pretty,
            trailing_newline: self.trailing_newline,
            schema_version: self.schema_version,
            debounce: self.debounce,
            periodic: self.periodic,
            retry: self.retry,
            max_bytes: self.max_bytes,
            write_mode: self.write_mode,
            recover_corrupt: self.recover_corrupt,
            paused: self.paused,
            skip_unchanged_writes: self.skip_unchanged_writes,
            auto_load: self.auto_load,
            auto_save_on_change: self.auto_save_on_change,
            marker: PhantomData,
        }
    }
}

#[derive(Component)]
pub struct DocumentStoreState<T> {
    pub phase: DocumentStorePhase,
    pub active_path: Option<PathBuf>,
    pub owner: Option<Entity>,
    pub loaded_revision: u64,
    pub saved_revision: u64,
    pub dirty: bool,
    pub saving: bool,
    pub last_error: Option<DocumentStoreError>,
    pub last_backup: Option<PathBuf>,
    pub(super) marker: PhantomData<fn() -> T>,
}

impl<T> Default for DocumentStoreState<T> {
    fn default() -> Self {
        Self {
            phase: DocumentStorePhase::Idle,
            active_path: None,
            owner: None,
            loaded_revision: 0,
            saved_revision: 0,
            dirty: false,
            saving: false,
            last_error: None,
            last_backup: None,
            marker: PhantomData,
        }
    }
}

impl<T> Clone for DocumentStoreState<T> {
    fn clone(&self) -> Self {
        Self {
            phase: self.phase,
            active_path: self.active_path.clone(),
            owner: self.owner,
            loaded_revision: self.loaded_revision,
            saved_revision: self.saved_revision,
            dirty: self.dirty,
            saving: self.saving,
            last_error: self.last_error.clone(),
            last_backup: self.last_backup.clone(),
            marker: PhantomData,
        }
    }
}

impl<T> fmt::Debug for DocumentStoreState<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DocumentStoreState")
            .field("phase", &self.phase)
            .field("active_path", &self.active_path)
            .field("owner", &self.owner)
            .field("loaded_revision", &self.loaded_revision)
            .field("saved_revision", &self.saved_revision)
            .field("dirty", &self.dirty)
            .field("saving", &self.saving)
            .field("last_error", &self.last_error)
            .field("last_backup", &self.last_backup)
            .finish()
    }
}

#[derive(Message)]
pub struct DocumentLoaded<T> {
    pub path: PathBuf,
    pub existed: bool,
    pub migrated_from: Option<u32>,
    pub result: Result<(), DocumentStoreError>,
    pub(super) marker: PhantomData<fn() -> T>,
}

impl<T> Clone for DocumentLoaded<T> {
    fn clone(&self) -> Self {
        Self {
            path: self.path.clone(),
            existed: self.existed,
            migrated_from: self.migrated_from,
            result: self.result.clone(),
            marker: PhantomData,
        }
    }
}

impl<T> fmt::Debug for DocumentLoaded<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DocumentLoaded")
            .field("path", &self.path)
            .field("existed", &self.existed)
            .field("migrated_from", &self.migrated_from)
            .field("result", &self.result)
            .finish()
    }
}

impl<T> PartialEq for DocumentLoaded<T> {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.existed == other.existed
            && self.migrated_from == other.migrated_from
            && self.result == other.result
    }
}

impl<T> Eq for DocumentLoaded<T> {}

#[derive(Message)]
pub struct DocumentSaved<T> {
    pub path: PathBuf,
    pub revision: u64,
    pub skipped: bool,
    pub result: Result<(), DocumentStoreError>,
    pub(super) marker: PhantomData<fn() -> T>,
}

impl<T> Clone for DocumentSaved<T> {
    fn clone(&self) -> Self {
        Self {
            path: self.path.clone(),
            revision: self.revision,
            skipped: self.skipped,
            result: self.result.clone(),
            marker: PhantomData,
        }
    }
}

impl<T> fmt::Debug for DocumentSaved<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DocumentSaved")
            .field("path", &self.path)
            .field("revision", &self.revision)
            .field("skipped", &self.skipped)
            .field("result", &self.result)
            .finish()
    }
}

impl<T> PartialEq for DocumentSaved<T> {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.revision == other.revision
            && self.skipped == other.skipped
            && self.result == other.result
    }
}

impl<T> Eq for DocumentSaved<T> {}

#[derive(Message)]
pub struct DocumentRecovered<T> {
    pub path: PathBuf,
    pub backup_path: PathBuf,
    pub error: DocumentStoreError,
    pub(super) marker: PhantomData<fn() -> T>,
}

impl<T> Clone for DocumentRecovered<T> {
    fn clone(&self) -> Self {
        Self {
            path: self.path.clone(),
            backup_path: self.backup_path.clone(),
            error: self.error.clone(),
            marker: PhantomData,
        }
    }
}

impl<T> fmt::Debug for DocumentRecovered<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("DocumentRecovered")
            .field("path", &self.path)
            .field("backup_path", &self.backup_path)
            .field("error", &self.error)
            .finish()
    }
}

impl<T> PartialEq for DocumentRecovered<T> {
    fn eq(&self, other: &Self) -> bool {
        self.path == other.path
            && self.backup_path == other.backup_path
            && self.error == other.error
    }
}

impl<T> Eq for DocumentRecovered<T> {}

#[derive(Message, Debug, PartialEq, Eq)]
#[vmux_macro::phantom_default(clone, copy)]
pub struct DocumentFlushRequest<T>(PhantomData<fn() -> T>);

#[derive(Message, Debug, PartialEq, Eq)]
#[vmux_macro::phantom_default(clone, copy)]
pub struct DocumentReloadRequest<T>(PhantomData<fn() -> T>);

#[derive(Component)]
pub(super) struct DocumentRuntime<T> {
    pub(super) last_seen_tick: Option<Tick>,
    pub(super) next_order: u64,
    pub(super) marker: PhantomData<fn() -> T>,
}

impl<T> Default for DocumentRuntime<T> {
    fn default() -> Self {
        Self {
            last_seen_tick: None,
            next_order: 0,
            marker: PhantomData,
        }
    }
}

#[derive(Component, Clone, Copy)]
pub(super) struct DocumentQueueOrder(pub(super) u64);

#[derive(Component)]
pub(super) struct QueuedDocumentLoad<T> {
    pub(super) ticket: StoreTicket,
    pub(super) spec: DocumentLoadSpec,
    pub(super) marker: PhantomData<fn() -> T>,
}

#[derive(Component)]
pub(super) struct QueuedDocumentSave<T> {
    pub(super) ticket: StoreTicket,
    pub(super) revision: u64,
    pub(super) spec: DocumentWriteSpec,
    pub(super) allow_retired_scope: bool,
    pub(super) marker: PhantomData<fn() -> T>,
}

#[derive(Component)]
pub(super) struct ActiveDocumentLoad<T> {
    pub(super) ticket: StoreTicket,
    pub(super) marker: PhantomData<fn() -> T>,
}

#[derive(Component)]
pub(super) struct ActiveDocumentSave<T> {
    pub(super) ticket: StoreTicket,
    pub(super) revision: u64,
    pub(super) marker: PhantomData<fn() -> T>,
}

#[derive(Component)]
pub(super) struct DocumentLoadOutput<T>(pub(super) DocumentReadOutcome<T>);

#[derive(Component)]
pub(super) struct DocumentSaveOutput<T> {
    pub(super) outcome: DocumentWriteOutcome,
    pub(super) marker: PhantomData<fn() -> T>,
}
