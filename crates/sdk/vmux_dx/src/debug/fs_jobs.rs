use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

use bevy_ecs::prelude::Component;
use sha2::{Digest, Sha256};
use vmux_job::Job;
use vmux_job::blocking::Lane;

use super::jobs::{
    DirectoryEntries, Done, FileBytes, FileDigest, IoJob, PathMetadata, PendingValue,
    TemporaryValue,
};
use crate::execution::Failure;
use crate::platform::{DxPlatform, Host, PlatformFs};
use crate::temporary::Temporary;

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct ReadFile(pub PathBuf);

impl IoJob for ReadFile {
    type Data = FileBytes;
}

impl Job for ReadFile {
    type Output = Result<FileBytes, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let file = Host::open_read_nofollow_nonblock(&self.0).map_err(|error| {
            if Host::is_symlink_loop_error(&error) {
                Failure::message("Debug input must be a regular file")
            } else {
                Failure::message(error.to_string())
            }
        })?;
        if !file
            .metadata()
            .map_err(|error| Failure::message(error.to_string()))?
            .is_file()
        {
            return Err(Failure::message("Debug input must be a regular file"));
        }
        let mut bytes = Vec::new();
        file.take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| Failure::message(error.to_string()))?;
        if bytes.len() > 1024 * 1024 {
            return Err(Failure::message("Debug metadata exceeds 1 MiB"));
        }
        Ok(FileBytes(bytes))
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct HashFile(pub PathBuf);

impl IoJob for HashFile {
    type Data = FileDigest;
}

impl Job for HashFile {
    type Output = Result<FileDigest, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let mut file = Host::open_read_nofollow_nonblock(&self.0).map_err(|error| {
            if Host::is_symlink_loop_error(&error) {
                Failure::message("Debug input must be a regular file")
            } else {
                Failure::message(error.to_string())
            }
        })?;
        if !file
            .metadata()
            .map_err(|error| Failure::message(error.to_string()))?
            .is_file()
        {
            return Err(Failure::message("Debug input must be a regular file"));
        }
        let mut hash = Sha256::new();
        let mut bytes = [0; 65536];
        loop {
            if vmux_job::blocking::BlockingCancellation::canceled() {
                return Err(Failure::message("Debug IO canceled"));
            }
            let count = file
                .read(&mut bytes)
                .map_err(|error| Failure::message(error.to_string()))?;
            if count == 0 {
                break;
            }
            hash.update(&bytes[..count]);
        }
        Ok(FileDigest(format!("{:x}", hash.finalize())))
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct InspectPath(pub PathBuf);

impl IoJob for InspectPath {
    type Data = PathMetadata;
}

impl Job for InspectPath {
    type Output = Result<PathMetadata, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        match fs::symlink_metadata(self.0) {
            Ok(metadata) => Ok(PathMetadata(Some(metadata))),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(PathMetadata(None)),
            Err(error) => Err(Failure::message(error.to_string())),
        }
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct ReadDirectory(pub PathBuf);

impl IoJob for ReadDirectory {
    type Data = DirectoryEntries;
}

impl Job for ReadDirectory {
    type Output = Result<DirectoryEntries, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let mut entries = Vec::new();
        for entry in fs::read_dir(self.0).map_err(|error| Failure::message(error.to_string()))? {
            if entries.len() == 4096 {
                return Err(Failure::message(
                    "Local artifact directory exceeds its metadata bounds",
                ));
            }
            let entry = entry.map_err(|error| Failure::message(error.to_string()))?;
            let metadata = fs::symlink_metadata(entry.path())
                .map_err(|error| Failure::message(error.to_string()))?;
            entries.push((entry.path(), metadata));
        }
        Ok(DirectoryEntries(entries))
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct CreateDirectory(pub PathBuf);

impl IoJob for CreateDirectory {
    type Data = Done;
}

impl Job for CreateDirectory {
    type Output = Result<Done, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        fs::create_dir_all(self.0).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Done)
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct CopyFile(pub PathBuf, pub PathBuf);

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct CloneExecutable(pub PathBuf, pub PathBuf);

impl IoJob for CloneExecutable {
    type Data = Done;
}

impl Job for CloneExecutable {
    type Output = Result<Done, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Executable snapshot canceled"));
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        Host::apply_nonblock(&mut options);
        let mut source = options
            .open(self.0)
            .map_err(|error| Failure::message(error.to_string()))?;
        let metadata = source
            .metadata()
            .map_err(|error| Failure::message(error.to_string()))?;
        if !metadata.is_file()
            || metadata.len() > 64 * 1024 * 1024
            || !Host::is_executable(&metadata)
        {
            return Err(Failure::message(
                "Workspace snapshot source must be a bounded regular executable",
            ));
        }
        let parent = self
            .1
            .parent()
            .ok_or_else(|| Failure::message("Executable snapshot destination has no parent"))?;
        let temporary =
            Temporary::create(parent, "vmux-executable-snapshot").map_err(Failure::from_error)?;
        let staging = temporary.path().join("executable");
        let mut dest_options = fs::OpenOptions::new();
        dest_options.write(true).create_new(true);
        Host::apply_create_mode(&mut dest_options, 0o600);
        let mut destination = dest_options
            .open(&staging)
            .map_err(|error| Failure::message(error.to_string()))?;
        BoundedCopy {
            limit: 64 * 1024 * 1024,
        }
        .copy(&mut source, &mut destination)?;
        destination
            .set_permissions(metadata.permissions())
            .map_err(|error| Failure::message(error.to_string()))?;
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Executable snapshot canceled"));
        }
        fs::hard_link(staging, self.1).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Done)
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

impl IoJob for CopyFile {
    type Data = Done;
}

impl Job for CopyFile {
    type Output = Result<Done, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        if self.0 != self.1
            && (!self.1.exists()
                || self
                    .0
                    .canonicalize()
                    .map_err(|error| Failure::message(error.to_string()))?
                    != self
                        .1
                        .canonicalize()
                        .map_err(|error| Failure::message(error.to_string()))?)
        {
            let parent = self
                .1
                .parent()
                .ok_or_else(|| Failure::message("Copy destination has no parent"))?;
            let temporary = Temporary::create(parent, ".vmux-copy").map_err(Failure::from_error)?;
            let staging = temporary.path().join("file");
            fs::copy(self.0, &staging).map_err(|error| Failure::message(error.to_string()))?;
            if vmux_job::blocking::BlockingCancellation::canceled() {
                return Err(Failure::message("Debug IO canceled"));
            }
            fs::rename(staging, self.1).map_err(|error| Failure::message(error.to_string()))?;
        }
        Ok(Done)
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct RemoveFile(pub PathBuf);

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct RemoveDirectory(pub PathBuf);

impl IoJob for RemoveDirectory {
    type Data = Done;
}

impl Job for RemoveDirectory {
    type Output = Result<Done, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        fs::remove_dir_all(self.0).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Done)
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

impl IoJob for RemoveFile {
    type Data = Done;
}

impl Job for RemoveFile {
    type Output = Result<Done, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        fs::remove_file(self.0).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Done)
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct LinkPath(pub PathBuf, pub PathBuf);

impl IoJob for LinkPath {
    type Data = Done;
}

impl Job for LinkPath {
    type Output = Result<Done, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        Host::create_symlink(&self.0, &self.1)
            .map_err(|error| Failure::message(error.to_string()))?;
        Ok(Done)
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct WriteFile(pub PathBuf, pub Vec<u8>);

impl IoJob for WriteFile {
    type Data = PendingValue;
}

impl Job for WriteFile {
    type Output = Result<PendingValue, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&self.0)
            .map_err(|error| Failure::message(error.to_string()))?;
        let pending = Arc::new(Pending(self.0));
        file.write_all(&self.1)
            .map_err(|error| Failure::message(error.to_string()))?;
        Ok(PendingValue { _lease: pending })
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct RenamePath(pub PathBuf, pub PathBuf);

impl IoJob for RenamePath {
    type Data = Done;
}

impl Job for RenamePath {
    type Output = Result<Done, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        fs::rename(self.0, self.1).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Done)
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct CreateTemporary;

impl IoJob for CreateTemporary {
    type Data = TemporaryValue;
}

impl Job for CreateTemporary {
    type Output = Result<TemporaryValue, Failure>;

    fn run(self) -> Self::Output {
        if vmux_job::blocking::BlockingCancellation::canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let directory = Temporary::create(&std::env::temp_dir(), "vmux-local-codesign")
            .map_err(|error| Failure::message(error.to_string()))?;
        Ok(TemporaryValue(Arc::new(directory)))
    }

    fn lane(&self) -> Lane {
        Lane::Process
    }
}

pub(super) struct BoundedCopy {
    pub(super) limit: u64,
}

impl BoundedCopy {
    pub(super) fn copy(
        self,
        source: &mut impl Read,
        destination: &mut impl Write,
    ) -> Result<(), Failure> {
        let mut bytes = [0; 65536];
        let mut size = 0u64;
        loop {
            if vmux_job::blocking::BlockingCancellation::canceled() {
                return Err(Failure::message("Executable snapshot canceled"));
            }
            let count = source
                .read(&mut bytes)
                .map_err(|error| Failure::message(error.to_string()))?;
            if count == 0 {
                break;
            }
            size += count as u64;
            if size > self.limit {
                return Err(Failure::message(
                    "Workspace executable snapshot exceeds 64 MiB",
                ));
            }
            destination
                .write_all(&bytes[..count])
                .map_err(|error| Failure::message(error.to_string()))?;
        }
        Ok(())
    }
}

pub struct Pending(PathBuf);

impl Drop for Pending {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
    }
}
