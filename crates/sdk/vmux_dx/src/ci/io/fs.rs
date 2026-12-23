use std::fs::OpenOptions;
use std::io::{Read, Write};
use std::path::{Component as PathComponent, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use bevy_ecs::prelude::Component;
pub(crate) use directory::{DirectoryFact, DirectoryProbe, Print, RemoveDirectory};
use sha2::{Digest, Sha256};
pub(crate) use sources::{CapturedSources, SourceFacts};
use vmux_job::Job;

use super::IoJob;
use crate::fs_jobs::ReadSymlinkMetadata;
use crate::platform::{DxPlatform, Host};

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
            match ReadSymlinkMetadata(path.clone()).run() {
                Ok(metadata) if metadata.file_type().is_symlink() => {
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

#[derive(Clone)]
pub(crate) struct ReadFile {
    pub(crate) location: Location,
    pub(crate) limit: u64,
}

impl IoJob for ReadFile {
    type Data = Bytes;
}

impl Job for ReadFile {
    type Output = Result<Bytes, String>;

    fn run(self) -> Self::Output {
        let path = self.location.resolve()?;
        let mut options = OpenOptions::new();
        options.read(true);
        Host::apply_nofollow_nonblock(&mut options);
        let mut file = options.open(path).map_err(|error| error.to_string())?;
        let metadata = file.metadata().map_err(|error| error.to_string())?;
        if !metadata.is_file() {
            return Err(format!(
                "CI input {:?} is not a regular file",
                self.location.relative
            ));
        }
        if metadata.len() > self.limit {
            return Err(format!(
                "CI input {:?} exceeds its bound: {} bytes > {} bytes",
                self.location.relative,
                metadata.len(),
                self.limit
            ));
        }
        let mut bytes = Vec::new();
        Read::by_ref(&mut file)
            .take(self.limit + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| error.to_string())?;
        if bytes.len() as u64 > self.limit {
            return Err("CI input exceeded its bound while reading".into());
        }
        Ok(Bytes(bytes))
    }
}

#[derive(Component, Clone)]
pub(crate) struct Bytes(pub Vec<u8>);

#[derive(Clone)]
pub(crate) struct Publish {
    pub(crate) location: Location,
    pub(crate) bytes: Vec<u8>,
    pub(crate) executable: bool,
}

impl IoJob for Publish {
    type Data = Written;
}

impl Job for Publish {
    type Output = Result<Written, String>;

    fn run(self) -> Self::Output {
        let path = self.location.resolve()?;
        let parent = path.parent().ok_or("Missing CI publication directory")?;
        std::fs::create_dir_all(parent).map_err(|error| error.to_string())?;
        let digest = format!("{:x}", Sha256::digest(&self.bytes));
        let fragment = digest.get(..16).unwrap_or(&digest).to_owned();
        static STAGING_SEQ: AtomicU64 = AtomicU64::new(0);
        let mut opened = None;
        for _ in 0..16 {
            let seq = STAGING_SEQ.fetch_add(1, Ordering::Relaxed);
            let candidate =
                parent.join(format!(".vmux-ci-{}-{seq}-{fragment}", std::process::id()));
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            Host::apply_nofollow_nonblock(&mut options);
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
        file.write_all(&self.bytes)
            .map_err(|error| error.to_string())?;
        let mode = if self.executable { 0o755 } else { 0o600 };
        Host::set_file_permissions_mode(&file, mode).map_err(|error| error.to_string())?;
        file.sync_all().map_err(|error| error.to_string())?;
        drop(file);
        self.location.resolve()?;
        std::fs::rename(&staging, &path).map_err(|error| error.to_string())?;
        owned.0 = PathBuf::new();
        Ok(Written)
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

#[derive(Clone)]
pub(crate) struct OptionalRead {
    pub(crate) location: Location,
    pub(crate) limit: u64,
}

impl IoJob for OptionalRead {
    type Data = OptionalBytes;
}

impl Job for OptionalRead {
    type Output = Result<OptionalBytes, String>;

    fn run(self) -> Self::Output {
        let path = self.location.resolve()?;
        if !path.exists() {
            return Ok(OptionalBytes(None));
        }
        let bytes = ReadFile {
            location: self.location,
            limit: self.limit,
        }
        .run()?;
        Ok(OptionalBytes(Some(bytes.0)))
    }
}

#[derive(Component, Clone)]
pub(crate) struct OptionalBytes(pub Option<Vec<u8>>);

#[derive(Clone)]
pub(crate) struct ProbeRead(pub ReadFile);

impl IoJob for ProbeRead {
    type Data = ProbedBytes;
}

impl Job for ProbeRead {
    type Output = Result<ProbedBytes, String>;

    fn run(self) -> Self::Output {
        Ok(ProbedBytes(self.0.run().map(|bytes| bytes.0)))
    }
}

#[derive(Component, Clone)]
pub(crate) struct ProbedBytes(pub Result<Vec<u8>, String>);

#[derive(Clone)]
pub(crate) struct SetTimes {
    pub(crate) location: Location,
    pub(crate) accessed: i128,
    pub(crate) modified: i128,
}

impl IoJob for SetTimes {
    type Data = Written;
}

impl Job for SetTimes {
    type Output = Result<Written, String>;

    fn run(self) -> Self::Output {
        let path = self.location.resolve()?;
        let atime = filetime::FileTime::from_unix_time(
            self.accessed.div_euclid(1_000_000_000) as i64,
            self.accessed.rem_euclid(1_000_000_000) as u32,
        );
        let mtime = filetime::FileTime::from_unix_time(
            self.modified.div_euclid(1_000_000_000) as i64,
            self.modified.rem_euclid(1_000_000_000) as u32,
        );
        filetime::set_file_times(path, atime, mtime).map_err(|error| error.to_string())?;
        Ok(Written)
    }
}

#[derive(Clone)]
pub(crate) struct RemoveFile(pub Location);

impl IoJob for RemoveFile {
    type Data = Written;
}

impl Job for RemoveFile {
    type Output = Result<Written, String>;

    fn run(self) -> Self::Output {
        let path = self.0.resolve()?;
        match std::fs::remove_file(path) {
            Ok(()) => Ok(Written),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Written),
            Err(error) => Err(error.to_string()),
        }
    }
}

#[derive(Clone)]
pub(crate) struct RemoveLink(pub Location);

impl IoJob for RemoveLink {
    type Data = Written;
}

impl Job for RemoveLink {
    type Output = Result<Written, String>;

    fn run(self) -> Self::Output {
        let parent = self.0.relative.parent().ok_or("Missing symlink parent")?;
        let parent = Location {
            root: self.0.root,
            relative: parent.into(),
        }
        .resolve()?;
        let name = self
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
        Ok(Written)
    }
}
