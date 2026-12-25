use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Component as PathComponent, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bevy_ecs::prelude::Component;
pub(crate) use directory::{DirectoryFact, DirectoryProbe, Print, RemoveDirectory};
use sha2::{Digest, Sha256};
pub(crate) use sources::{CapturedSources, SourceFacts, SourceSnapshot};
use vmux_job::CancelToken;

use super::Payload;
use vmux_dx::fs_jobs::ReadSymlinkMetadata;

mod directory;
mod sources;

#[derive(Clone)]
pub(crate) struct Location {
    pub(crate) root: PathBuf,
    pub(crate) relative: PathBuf,
}

impl Location {
    pub(crate) fn new(root: impl Into<PathBuf>, relative: impl Into<PathBuf>) -> Self {
        Self {
            root: root.into(),
            relative: relative.into(),
        }
    }

    pub(crate) fn resolve(&self) -> Result<PathBuf, String> {
        let root = self
            .root
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if self.relative.is_absolute() || self.relative.as_os_str().is_empty() {
            return Err("CI path must be relative to its checkout".into());
        }
        let mut path = root.clone();
        for part in self.relative.components() {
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
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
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
        let path = job.location.resolve()?;
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = vmux_dx::platform::NofollowNonblock::from(&mut options);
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
        let path = job.location.resolve()?;
        let parent = path.parent().ok_or("Missing CI publication directory")?;
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let digest = format!("{:x}", Sha256::digest(&job.bytes));
        let fragment = digest.get(..16).unwrap_or(&digest).to_owned();
        static STAGING_SEQ: AtomicU64 = AtomicU64::new(0);
        let mut opened = None;
        for _ in 0..16 {
            let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate =
                parent.join(format!(".vmux-ci-{}-{seq}-{fragment}", std::process::id()));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            let _ = vmux_dx::platform::NofollowNonblock::from(&mut options);
            match options.open(&candidate) {
                Ok(file) => {
                    opened = Some((candidate, file));
                    break;
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error.to_string()),
            }
        }
        let (staging, mut file) =
            opened.ok_or_else(|| "Unable to create unique CI staging file".to_string())?;
        let mut owned = Staging(staging.clone());
        file.write_all(&job.bytes)
            .map_err(|error| error.to_string())?;
        let mode = if job.executable { 0o755 } else { 0o600 };
        vmux_dx::platform::FilePermissionsModeSet::try_from((&file, mode))
            .map(|value| value.0)
            .map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
        drop(file);
        job.location.resolve()?;
        std::fs::rename(&staging, &path).map_err(|error| error.to_string())?;
        owned.0 = PathBuf::new();
        Ok(Self(()))
    }
}

struct Staging(PathBuf);

impl Drop for Staging {
    fn drop(&mut self) {
        if !self.0.as_os_str().is_empty() {
            let _ = std::fs::remove_file(&self.0);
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
        let path = job.location.resolve()?;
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

impl TryFrom<(SetTimes, CancelToken)> for Payload<()> {
    type Error = String;

    fn try_from((job, _cancel): (SetTimes, CancelToken)) -> Result<Self, String> {
        let path = job.location.resolve()?;
        let atime = filetime::FileTime::from_unix_time(
            job.accessed.div_euclid(1_000_000_000) as i64,
            job.accessed.rem_euclid(1_000_000_000) as u32,
        );
        let mtime = filetime::FileTime::from_unix_time(
            job.modified.div_euclid(1_000_000_000) as i64,
            job.modified.rem_euclid(1_000_000_000) as u32,
        );
        filetime::set_file_times(path, atime, mtime).map_err(|error| error.to_string())?;
        Ok(Self(()))
    }
}

#[derive(Component, Clone)]
pub(crate) struct RemoveFile(pub Location);

impl TryFrom<(RemoveFile, CancelToken)> for Payload<()> {
    type Error = String;

    fn try_from((job, _cancel): (RemoveFile, CancelToken)) -> Result<Self, String> {
        let path = job.0.resolve()?;
        match std::fs::remove_file(path) {
            Ok(()) => Ok(Self(())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self(())),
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
        let parent = Location {
            root: job.0.root,
            relative: parent.into(),
        }
        .resolve()?;
        let name = job
            .0
            .relative
            .file_name()
            .ok_or("Missing symlink filename")?;
        let path = parent.join(name);
        match path.symlink_metadata() {
            Ok(metadata) if metadata.file_type().is_symlink() => {
                std::fs::remove_file(path).map_err(|error| error.to_string())?;
            }
            Ok(_) => {}
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        Ok(Self(()))
    }
}
