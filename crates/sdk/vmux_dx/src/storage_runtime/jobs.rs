use std::ffi::OsString;
use std::fs::{self, File, Metadata, OpenOptions};
use std::io::Read;
use std::path::PathBuf;
use std::process::Output;
use std::sync::{Arc, Mutex};

use bevy_ecs::prelude::Component;
use vmux_job::CancelToken;

use crate::environment::Environment;
use crate::execution::{Execution, Failure};

const MAX_DIRECTORY_ENTRIES: usize = 4096;

pub(crate) const DEFAULT_DIRECTORY_BATCH: usize = 512;

#[derive(Component, Default)]
pub(crate) struct Io;

pub(crate) struct Payload<T>(pub(crate) T);

#[derive(Component, Clone)]
#[component(immutable)]
#[require(Io)]
pub(crate) struct Inspect(pub PathBuf);

impl TryFrom<(Inspect, CancelToken)> for Payload<Option<Metadata>> {
    type Error = Failure;

    fn try_from((job, cancel): (Inspect, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Storage IO canceled"));
        }
        match fs::symlink_metadata(job.0) {
            Ok(metadata) => Ok(Self(Some(metadata))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self(None)),
            Err(error) => Err(Failure::message(error.to_string())),
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(Io)]
pub(crate) struct Canonicalize(pub PathBuf);

impl TryFrom<(Canonicalize, CancelToken)> for Payload<PathBuf> {
    type Error = Failure;

    fn try_from((job, cancel): (Canonicalize, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Storage IO canceled"));
        }
        job.0
            .canonicalize()
            .map(Self)
            .map_err(|error| Failure::message(error.to_string()))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(Io)]
pub(crate) struct ReadDirectory(pub PathBuf);

impl TryFrom<(ReadDirectory, CancelToken)> for Payload<Vec<(PathBuf, Metadata)>> {
    type Error = Failure;

    fn try_from((job, cancel): (ReadDirectory, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Storage IO canceled"));
        }
        let entries = fs::read_dir(&job.0).map_err(|error| Failure::message(error.to_string()))?;
        let mut observed = Vec::new();
        for entry in entries {
            if cancel.is_canceled() {
                return Err(Failure::message("Storage IO canceled"));
            }
            if observed.len() >= MAX_DIRECTORY_ENTRIES {
                return Err(Failure::message(format!(
                    "Storage directory {} exceeds {} entries",
                    job.0.display(),
                    MAX_DIRECTORY_ENTRIES
                )));
            }
            let entry = entry.map_err(|error| Failure::message(error.to_string()))?;
            let path = entry.path();
            let metadata =
                fs::symlink_metadata(&path).map_err(|error| Failure::message(error.to_string()))?;
            observed.push((path, metadata));
        }
        Ok(Self(observed))
    }
}

pub(crate) type DirectoryCursor = Arc<Mutex<Option<fs::ReadDir>>>;

#[derive(Component, Clone)]
#[component(immutable)]
#[require(Io)]
pub(crate) struct ReadDirectoryBatch {
    pub path: PathBuf,
    pub cursor: Option<DirectoryCursor>,
    pub batch: usize,
}

#[derive(Clone)]
pub(crate) struct DirectoryBatchValue {
    pub path: PathBuf,
    pub entries: Vec<(PathBuf, Metadata)>,
    pub next: Option<DirectoryCursor>,
}

impl TryFrom<(ReadDirectoryBatch, CancelToken)> for Payload<DirectoryBatchValue> {
    type Error = Failure;

    fn try_from((job, cancel): (ReadDirectoryBatch, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Storage IO canceled"));
        }
        let cursor = match job.cursor {
            Some(cursor) => cursor,
            None => {
                let reader =
                    fs::read_dir(&job.path).map_err(|error| Failure::message(error.to_string()))?;
                Arc::new(Mutex::new(Some(reader)))
            }
        };
        let target = job.batch.max(1);
        let mut observed = Vec::with_capacity(target.min(DEFAULT_DIRECTORY_BATCH));
        let mut eof = false;
        {
            let mut guard = cursor
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            let Some(reader) = guard.as_mut() else {
                return Ok(Self(DirectoryBatchValue {
                    path: job.path,
                    entries: observed,
                    next: None,
                }));
            };
            while observed.len() < target {
                if cancel.is_canceled() {
                    *guard = None;
                    return Err(Failure::message("Storage IO canceled"));
                }
                match reader.next() {
                    Some(Ok(entry)) => {
                        let path = entry.path();
                        let metadata = match fs::symlink_metadata(&path) {
                            Ok(metadata) => metadata,
                            Err(error) => {
                                *guard = None;
                                return Err(Failure::message(error.to_string()));
                            }
                        };
                        observed.push((path, metadata));
                    }
                    Some(Err(error)) => {
                        *guard = None;
                        return Err(Failure::message(error.to_string()));
                    }
                    None => {
                        *guard = None;
                        eof = true;
                        break;
                    }
                }
            }
        }
        Ok(Self(DirectoryBatchValue {
            path: job.path,
            entries: observed,
            next: if eof { None } else { Some(cursor) },
        }))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(Io)]
pub(crate) struct ReadFile(pub PathBuf);

impl TryFrom<(ReadFile, CancelToken)> for Payload<Vec<u8>> {
    type Error = Failure;

    fn try_from((job, cancel): (ReadFile, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Storage IO canceled"));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = crate::platform::Nonblock::from(&mut options);
        let file = options
            .open(job.0)
            .map_err(|error| Failure::message(error.to_string()))?;
        if !file
            .metadata()
            .map_err(|error| Failure::message(error.to_string()))?
            .is_file()
        {
            return Err(Failure::message("Storage input must be a regular file"));
        }
        let mut bytes = Vec::new();
        file.take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| Failure::message(error.to_string()))?;
        if bytes.len() > 1024 * 1024 {
            return Err(Failure::message("Storage metadata exceeds 1 MiB"));
        }
        Ok(Self(bytes))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(Io)]
pub(crate) struct Open(pub PathBuf, pub OpenOptions);

impl TryFrom<(Open, CancelToken)> for Payload<Arc<File>> {
    type Error = Failure;

    fn try_from((job, cancel): (Open, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Storage IO canceled"));
        }
        let file = job
            .1
            .open(job.0)
            .map_err(|error| Failure::message(error.to_string()))?;
        if !file
            .metadata()
            .map_err(|error| Failure::message(error.to_string()))?
            .is_file()
        {
            return Err(Failure::message("Cargo lock must be a regular file"));
        }
        Ok(Self(Arc::new(file)))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(Io)]
pub(crate) struct Remove {
    pub path: PathBuf,
    pub directory: bool,
    pub lock: Option<Arc<File>>,
}

impl TryFrom<(Remove, CancelToken)> for Payload<()> {
    type Error = Failure;

    fn try_from((job, cancel): (Remove, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Storage IO canceled"));
        }
        let _lock = job.lock;
        let result = if job.directory {
            fs::remove_dir_all(job.path)
        } else {
            fs::remove_file(job.path)
        };
        result
            .map(Self)
            .map_err(|error| Failure::message(error.to_string()))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(Io)]
pub(crate) struct Capture {
    pub environment: Environment,
    pub directory: PathBuf,
    pub program: OsString,
    pub arguments: Vec<OsString>,
}

impl TryFrom<(Capture, CancelToken)> for Payload<Output> {
    type Error = Failure;

    fn try_from((job, cancel): (Capture, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Storage IO canceled"));
        }
        let mut command = job.environment.command(job.program, &job.directory);
        command.args(job.arguments);
        Execution::new(command)
            .with_cancel(&cancel)
            .output_any(None)
            .map(Self)
            .map_err(Failure::from_error)
    }
}

#[derive(Component, Clone)]
#[require(Io)]
pub(crate) struct PathMetadata(pub Option<Metadata>);

impl From<Option<Metadata>> for PathMetadata {
    fn from(value: Option<Metadata>) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[require(Io)]
pub(crate) struct CanonicalPath(pub PathBuf);

impl From<PathBuf> for CanonicalPath {
    fn from(value: PathBuf) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[require(Io)]
pub(crate) struct DirectoryEntries(pub Vec<(PathBuf, Metadata)>);

impl From<Vec<(PathBuf, Metadata)>> for DirectoryEntries {
    fn from(value: Vec<(PathBuf, Metadata)>) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[require(Io)]
pub(crate) struct DirectoryBatch {
    pub path: PathBuf,
    pub entries: Vec<(PathBuf, Metadata)>,
    pub next: Option<DirectoryCursor>,
}

impl From<DirectoryBatchValue> for DirectoryBatch {
    fn from(value: DirectoryBatchValue) -> Self {
        Self {
            path: value.path,
            entries: value.entries,
            next: value.next,
        }
    }
}

#[derive(Component, Clone)]
#[require(Io)]
pub(crate) struct FileBytes(pub Vec<u8>);

impl From<Vec<u8>> for FileBytes {
    fn from(value: Vec<u8>) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[require(Io)]
pub(crate) struct OpenedFile(pub Arc<File>);

impl From<Arc<File>> for OpenedFile {
    fn from(value: Arc<File>) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[require(Io)]
pub(crate) struct ToolOutput(pub Output);

impl From<Output> for ToolOutput {
    fn from(value: Output) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[require(Io)]
pub(crate) struct Done;

impl From<()> for Done {
    fn from((): ()) -> Self {
        Self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn read_directory_batch_streams_large_directories_in_bounded_chunks_until_eof() {
        let directory = tempfile::tempdir().unwrap();
        for index in 0..4200 {
            fs::write(directory.path().join(format!("dep-{index}.d")), b"").unwrap();
        }
        let mut cursor = None;
        let mut batches = 0usize;
        let mut seen = std::collections::BTreeSet::new();
        loop {
            let batch = Payload::<DirectoryBatchValue>::try_from((
                ReadDirectoryBatch {
                    path: directory.path().to_path_buf(),
                    cursor,
                    batch: DEFAULT_DIRECTORY_BATCH,
                },
                CancelToken::none(),
            ))
            .unwrap()
            .0;
            assert!(batch.entries.len() <= DEFAULT_DIRECTORY_BATCH);
            batches += 1;
            for (path, _) in batch.entries {
                assert!(seen.insert(path));
            }
            match batch.next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(seen.len(), 4200);
        assert!(batches >= 9);
    }
}
