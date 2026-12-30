use std::fs::{self, FileTimes, OpenOptions};
use std::io::{ErrorKind, Read, Write};
use std::path::{Component as PathComponent, PathBuf};
use std::process;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::platform::NofollowNonblock;
use bevy_ecs::prelude::Component;
pub(crate) use directory::{DirectoryFact, DirectoryProbe, Print, RemoveDirectory};
use sha2::{Digest, Sha256};
pub(crate) use sources::{CapturedSources, SourceFacts, SourceSnapshot};
use vmux_job::CancelToken;

use super::Payload;
use crate::fs_jobs::ReadSymlinkMetadata;

mod directory;
mod sources;

#[derive(Clone)]
pub(crate) struct Location {
    pub(crate) root: PathBuf,
    pub(crate) relative: PathBuf,
}

impl<R: Into<PathBuf>, P: Into<PathBuf>> From<(R, P)> for Location {
    fn from((root, relative): (R, P)) -> Self {
        Self {
            root: root.into(),
            relative: relative.into(),
        }
    }
}

impl TryFrom<&Location> for PathBuf {
    type Error = String;

    fn try_from(location: &Location) -> Result<Self, String> {
        let root = location
            .root
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if location.relative.is_absolute() || location.relative.as_os_str().is_empty() {
            return Err("CI path must be relative to its checkout".into());
        }
        let mut path = root.clone();
        for part in location.relative.components() {
            match part {
                PathComponent::Normal(part) => path.push(part),
                PathComponent::CurDir => continue,
                _ => return Err("CI path escapes its checkout".into()),
            }
            match ReadSymlinkMetadata::try_from(path.clone()) {
                Ok(ReadSymlinkMetadata(metadata)) if metadata.file_type().is_symlink() => {
                    return Err("CI paths must not contain symbolic links".into());
                }
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::NotFound => {}
                Err(error) => return Err(error.to_string()),
            }
        }
        if path == root {
            return Err("CI path must be inside its checkout".into());
        }
        Ok(path)
    }
}

#[derive(Component, Clone)]
pub(crate) struct ReadFile {
    pub(crate) location: Location,
    pub(crate) limit: u64,
}

impl TryFrom<(ReadFile, CancelToken)> for Payload<Vec<u8>> {
    type Error = String;

    fn try_from((job, _cancel): (ReadFile, CancelToken)) -> Result<Self, String> {
        let path = PathBuf::try_from(&job.location)?;
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = NofollowNonblock::from(&mut options);
        let mut file = options.open(path).map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        if !metadata.is_file() {
            return Err(format!(
                "CI input {:?} is not a regular file",
                job.location.relative
            ));
        }
        if metadata.len() > job.limit {
            return Err(format!(
                "CI input {:?} exceeds its bound: {} bytes > {} bytes",
                job.location.relative,
                metadata.len(),
                job.limit
            ));
        }
        let mut bytes = Vec::new();
        Read::by_ref(&mut file)
            .take(job.limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > job.limit {
            return Err("CI input exceeded its bound while reading".into());
        }
        Ok(Self(bytes))
    }
}

#[derive(Component, Clone)]
pub(crate) struct Bytes(pub Vec<u8>);

impl From<Vec<u8>> for Bytes {
    fn from(bytes: Vec<u8>) -> Self {
        Self(bytes)
    }
}

#[derive(Component, Clone)]
pub(crate) struct Publish {
    pub(crate) location: Location,
    pub(crate) bytes: Vec<u8>,
    pub(crate) executable: bool,
}

impl TryFrom<(Publish, CancelToken)> for Payload<()> {
    type Error = String;

    fn try_from((job, _cancel): (Publish, CancelToken)) -> Result<Self, String> {
        let path = PathBuf::try_from(&job.location)?;
        let parent = path.parent().ok_or("Missing CI publication directory")?;
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let digest = format!("{:x}", Sha256::digest(&job.bytes));
        let fragment = digest.get(..16).unwrap_or(&digest).to_owned();
        let mut opened = None;
        for _ in 0..16 {
            let seq = vmux_path::AtomicFile::next_temp_sequence();
            let candidate = parent.join(format!(".vmux-ci-{}-{seq}-{fragment}", process::id()));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            let _ = NofollowNonblock::from(&mut options);
            match options.open(&candidate) {
                Ok(file) => {
                    opened = Some((candidate, file));
                    break;
                }
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.to_string()),
            }
        }
        let (staging, mut file) =
            opened.ok_or_else(|| "Unable to create unique CI staging file".to_string())?;
        let mut owned = Staging(staging.clone());
        file.write_all(&job.bytes)
            .map_err(|error| error.to_string())?;
        let mode = if job.executable { 0o755 } else { 0o600 };
        crate::platform::FilePermissionsModeSet::try_from((&file, mode))
            .map(|value| value.0)
            .map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
        drop(file);
        PathBuf::try_from(&job.location)?;
        fs::rename(&staging, &path).map_err(|error| error.to_string())?;
        owned.0 = PathBuf::new();
        Ok(Self(()))
    }
}

struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = fs::remove_file(&self.0);
        }
    }
}

#[derive(Component, Clone)]
pub(crate) struct Written;

impl From<()> for Written {
    fn from((): ()) -> Self {
        Self
    }
}

#[derive(Component, Clone)]
pub(crate) struct OptionalRead {
    pub(crate) location: Location,
    pub(crate) limit: u64,
}

impl TryFrom<(OptionalRead, CancelToken)> for Payload<Option<Vec<u8>>> {
    type Error = String;

    fn try_from((job, cancel): (OptionalRead, CancelToken)) -> Result<Self, String> {
        let path = PathBuf::try_from(&job.location)?;
        if !path.exists() {
            return Ok(Self(None));
        }
        let bytes = Payload::<Vec<u8>>::try_from((
            ReadFile {
                location: job.location,
                limit: job.limit,
            },
            cancel,
        ))?
        .0;
        Ok(Self(Some(bytes)))
    }
}

#[derive(Component, Clone)]
pub(crate) struct OptionalBytes(pub Option<Vec<u8>>);

impl From<Option<Vec<u8>>> for OptionalBytes {
    fn from(bytes: Option<Vec<u8>>) -> Self {
        Self(bytes)
    }
}

#[derive(Component, Clone)]
pub(crate) struct ProbeRead {
    pub(crate) location: Location,
    pub(crate) limit: u64,
}

impl From<ReadFile> for ProbeRead {
    fn from(read: ReadFile) -> Self {
        Self {
            location: read.location,
            limit: read.limit,
        }
    }
}

impl TryFrom<(ProbeRead, CancelToken)> for Payload<Result<Vec<u8>, String>> {
    type Error = String;

    fn try_from((job, cancel): (ProbeRead, CancelToken)) -> Result<Self, String> {
        Ok(Self(
            Payload::<Vec<u8>>::try_from((
                ReadFile {
                    location: job.location,
                    limit: job.limit,
                },
                cancel,
            ))
            .map(|value| value.0),
        ))
    }
}

#[derive(Component, Clone)]
pub(crate) struct ProbedBytes(pub Result<Vec<u8>, String>);

impl From<Result<Vec<u8>, String>> for ProbedBytes {
    fn from(bytes: Result<Vec<u8>, String>) -> Self {
        Self(bytes)
    }
}

#[derive(Component, Clone)]
pub(crate) struct SetTimes {
    pub(crate) location: Location,
    pub(crate) accessed: i128,
    pub(crate) modified: i128,
}

struct UnixNanos(i128);

impl TryFrom<UnixNanos> for SystemTime {
    type Error = String;

    fn try_from(value: UnixNanos) -> Result<Self, Self::Error> {
        if value.0 >= 0 {
            let secs = u64::try_from(value.0 / 1_000_000_000).map_err(|error| error.to_string())?;
            let subsec = (value.0 % 1_000_000_000) as u32;
            UNIX_EPOCH
                .checked_add(Duration::new(secs, subsec))
                .ok_or_else(|| "timestamp overflow".to_string())
        } else {
            let magnitude = value.0.unsigned_abs();
            let secs =
                u64::try_from(magnitude / 1_000_000_000).map_err(|error| error.to_string())?;
            let subsec = (magnitude % 1_000_000_000) as u32;
            UNIX_EPOCH
                .checked_sub(Duration::new(secs, subsec))
                .ok_or_else(|| "timestamp underflow".to_string())
        }
    }
}

impl TryFrom<(SetTimes, CancelToken)> for Payload<()> {
    type Error = String;

    fn try_from((job, _cancel): (SetTimes, CancelToken)) -> Result<Self, String> {
        let path = PathBuf::try_from(&job.location)?;
        let atime = SystemTime::try_from(UnixNanos(job.accessed))?;
        let mtime = SystemTime::try_from(UnixNanos(job.modified))?;
        let times = FileTimes::new().set_accessed(atime).set_modified(mtime);
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = NofollowNonblock::from(&mut options);
        let file = options.open(&path).map_err(|error| error.to_string())?;
        file.set_times(times).map_err(|error| error.to_string())?;
        Ok(Self(()))
    }
}

#[derive(Component, Clone)]
pub(crate) struct RemoveFile(pub Location);

impl TryFrom<(RemoveFile, CancelToken)> for Payload<()> {
    type Error = String;

    fn try_from((job, _cancel): (RemoveFile, CancelToken)) -> Result<Self, String> {
        let path = PathBuf::try_from(&job.0)?;
        match fs::remove_file(path) {
            Ok(()) => Ok(Self(())),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self(())),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[derive(Component, Clone)]
pub(crate) struct RemoveLink(pub Location);

impl TryFrom<(RemoveLink, CancelToken)> for Payload<()> {
    type Error = String;

    fn try_from((job, _cancel): (RemoveLink, CancelToken)) -> Result<Self, String> {
        let parent = job.0.relative.parent().ok_or("Missing symlink parent")?;
        let parent = PathBuf::try_from(&Location {
            root: job.0.root,
            relative: parent.into(),
        })?;
        let name = job
            .0
            .relative
            .file_name()
            .ok_or("Missing symlink filename")?;
        let path = parent.join(name);
        match path.symlink_metadata() {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                fs::remove_file(path).map_err(|error| error.to_string())?;
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        Ok(Self(()))
    }
}
