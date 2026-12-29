use std::env;
use std::fs::{self, Metadata};
use std::io::{ErrorKind, Read, Write};
use std::path::PathBuf;
use std::sync::Arc;

use bevy_ecs::prelude::Component;
use sha2::{Digest, Sha256};
use vmux_job::CancelToken;

use super::jobs::{Guard, Payload};
use crate::execution::Failure;
use crate::temporary::Temporary;

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct ReadFile(pub PathBuf);

impl TryFrom<(ReadFile, CancelToken, Arc<Guard>)> for Payload<Vec<u8>> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (ReadFile, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let file = crate::platform::OpenedReadNofollowNonblock::try_from(job.0.as_ref())
            .map(|value| value.0)
            .map_err(|error| {
                if crate::platform::SymlinkLoopError::from(&error).0 {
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
        Ok(Self(bytes))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct HashFile(pub PathBuf);

impl TryFrom<(HashFile, CancelToken, Arc<Guard>)> for Payload<String> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (HashFile, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let mut file = crate::platform::OpenedReadNofollowNonblock::try_from(job.0.as_ref())
            .map(|value| value.0)
            .map_err(|error| {
                if crate::platform::SymlinkLoopError::from(&error).0 {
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
            if cancel.is_canceled() {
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
        Ok(Self(format!("{:x}", hash.finalize())))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct InspectPath(pub PathBuf);

impl TryFrom<(InspectPath, CancelToken, Arc<Guard>)> for Payload<Option<Metadata>> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (InspectPath, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        match fs::symlink_metadata(job.0) {
            Ok(metadata) => Ok(Self(Some(metadata))),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(Self(None)),
            Err(error) => Err(Failure::message(error.to_string())),
        }
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct ReadDirectory(pub PathBuf);

impl TryFrom<(ReadDirectory, CancelToken, Arc<Guard>)> for Payload<Vec<(PathBuf, Metadata)>> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (ReadDirectory, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let mut entries = Vec::new();
        for entry in fs::read_dir(job.0).map_err(|error| Failure::message(error.to_string()))? {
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
        Ok(Self(entries))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct CreateDirectory(pub PathBuf);

impl TryFrom<(CreateDirectory, CancelToken, Arc<Guard>)> for Payload<()> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (CreateDirectory, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        fs::create_dir_all(job.0).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(()))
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

impl TryFrom<(CloneExecutable, CancelToken, Arc<Guard>)> for Payload<()> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (CloneExecutable, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Executable snapshot canceled"));
        }
        let mut options = fs::OpenOptions::new();
        options.read(true);
        let _ = crate::platform::Nonblock::from(&mut options);
        let mut source = options
            .open(job.0)
            .map_err(|error| Failure::message(error.to_string()))?;
        let metadata = source
            .metadata()
            .map_err(|error| Failure::message(error.to_string()))?;
        if !metadata.is_file()
            || metadata.len() > 64 * 1024 * 1024
            || !crate::platform::ExecutableFile::from(&metadata).0
        {
            return Err(Failure::message(
                "Workspace snapshot source must be a bounded regular executable",
            ));
        }
        let parent = job
            .1
            .parent()
            .ok_or_else(|| Failure::message("Executable snapshot destination has no parent"))?;
        let temporary =
            Temporary::create(parent, "vmux-executable-snapshot").map_err(Failure::from_error)?;
        let staging = temporary.path().join("executable");
        let mut dest_options = fs::OpenOptions::new();
        dest_options.write(true).create_new(true);
        let _ = crate::platform::CreateMode::from((&mut dest_options, 0o600));
        let mut destination = dest_options
            .open(&staging)
            .map_err(|error| Failure::message(error.to_string()))?;
        BoundedCopy {
            limit: 64 * 1024 * 1024,
        }
        .copy(&mut source, &mut destination, &cancel)?;
        destination
            .set_permissions(metadata.permissions())
            .map_err(|error| Failure::message(error.to_string()))?;
        if cancel.is_canceled() {
            return Err(Failure::message("Executable snapshot canceled"));
        }
        fs::hard_link(staging, job.1).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(()))
    }
}

impl TryFrom<(CopyFile, CancelToken, Arc<Guard>)> for Payload<()> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (CopyFile, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        if job.0 != job.1
            && (!job.1.exists()
                || job
                    .0
                    .canonicalize()
                    .map_err(|error| Failure::message(error.to_string()))?
                    != job
                        .1
                        .canonicalize()
                        .map_err(|error| Failure::message(error.to_string()))?)
        {
            let parent = job
                .1
                .parent()
                .ok_or_else(|| Failure::message("Copy destination has no parent"))?;
            let temporary = Temporary::create(parent, ".vmux-copy").map_err(Failure::from_error)?;
            let staging = temporary.path().join("file");
            fs::copy(job.0, &staging).map_err(|error| Failure::message(error.to_string()))?;
            if cancel.is_canceled() {
                return Err(Failure::message("Debug IO canceled"));
            }
            fs::rename(staging, job.1).map_err(|error| Failure::message(error.to_string()))?;
        }
        Ok(Self(()))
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

impl TryFrom<(RemoveDirectory, CancelToken, Arc<Guard>)> for Payload<()> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (RemoveDirectory, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        fs::remove_dir_all(job.0).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(()))
    }
}

impl TryFrom<(RemoveFile, CancelToken, Arc<Guard>)> for Payload<()> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (RemoveFile, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        fs::remove_file(job.0).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(()))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct LinkPath(pub PathBuf, pub PathBuf);

impl TryFrom<(LinkPath, CancelToken, Arc<Guard>)> for Payload<()> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (LinkPath, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        crate::platform::SymlinkCreated::try_from((job.0.as_ref(), job.1.as_ref()))
            .map(|value| value.0)
            .map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(()))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct WriteFile(pub PathBuf, pub Vec<u8>);

impl TryFrom<(WriteFile, CancelToken, Arc<Guard>)> for Payload<Arc<Pending>> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (WriteFile, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&job.0)
            .map_err(|error| Failure::message(error.to_string()))?;
        let pending = Arc::new(Pending(job.0));
        file.write_all(&job.1)
            .map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(pending))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct RenamePath(pub PathBuf, pub PathBuf);

impl TryFrom<(RenamePath, CancelToken, Arc<Guard>)> for Payload<()> {
    type Error = Failure;

    fn try_from(
        (job, cancel, _guard): (RenamePath, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        fs::rename(job.0, job.1).map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(()))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
#[require(crate::debug::Io)]
pub struct CreateTemporary;

impl TryFrom<(CreateTemporary, CancelToken, Arc<Guard>)> for Payload<Arc<Temporary>> {
    type Error = Failure;

    fn try_from(
        (_job, cancel, _guard): (CreateTemporary, CancelToken, Arc<Guard>),
    ) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Debug IO canceled"));
        }
        let directory = Temporary::create(&env::temp_dir(), "vmux-local-codesign")
            .map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(Arc::new(directory)))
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
        cancel: &CancelToken,
    ) -> Result<(), Failure> {
        let mut bytes = [0; 65536];
        let mut size = 0u64;
        loop {
            if cancel.is_canceled() {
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
