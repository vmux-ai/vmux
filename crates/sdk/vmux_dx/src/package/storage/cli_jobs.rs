use std::fs::{File, OpenOptions};
use std::io::Read;
use std::path::PathBuf;
use std::sync::Arc;

use bevy_ecs::prelude::Component;
use flate2::write::GzEncoder;
use vmux_job::CancelToken;

use crate::execution::Failure;
use crate::package::storage::Payload;
use crate::temporary::Temporary;

#[derive(Component, Clone)]
#[component(immutable)]
pub(crate) struct CreateTemporary {
    pub parent: PathBuf,
    pub prefix: String,
}

impl TryFrom<(CreateTemporary, CancelToken)> for Payload<Arc<Temporary>> {
    type Error = Failure;

    fn try_from((job, cancel): (CreateTemporary, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Packaging canceled"));
        }
        Temporary::create(&job.parent, &job.prefix)
            .map(|value| Self(Arc::new(value)))
            .map_err(Failure::from_error)
    }
}

#[derive(Component, Clone)]
pub(crate) struct Directory(pub Arc<Temporary>);

impl From<Arc<Temporary>> for Directory {
    fn from(value: Arc<Temporary>) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
pub(crate) struct WriteArchive {
    pub binary: PathBuf,
    pub destination: PathBuf,
}

impl TryFrom<(WriteArchive, CancelToken)> for Payload<()> {
    type Error = Failure;

    fn try_from((job, cancel): (WriteArchive, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Packaging canceled"));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = crate::platform::NofollowNonblock::from(&mut options);
        let binary = options
            .open(job.binary)
            .map_err(|error| Failure::message(error.to_string()))?;
        let metadata = binary
            .metadata()
            .map_err(|error| Failure::message(error.to_string()))?;
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > 64 * 1024 * 1024 {
            return Err(Failure::message(
                "Standalone release CLI has an invalid size",
            ));
        }
        let output =
            File::create(job.destination).map_err(|error| Failure::message(error.to_string()))?;
        let encoder = GzEncoder::new(output, flate2::Compression::default());
        let mut archive = tar::Builder::new(encoder);
        let mut header = tar::Header::new_gnu();
        header.set_size(metadata.len());
        header.set_mode(0o755);
        header.set_cksum();
        archive
            .append_data(&mut header, "vmux", binary)
            .map_err(|error| Failure::message(error.to_string()))?;
        let encoder = archive
            .into_inner()
            .map_err(|error| Failure::message(error.to_string()))?;
        encoder
            .finish()
            .map_err(|error| Failure::message(error.to_string()))?
            .sync_all()
            .map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(()))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
pub(crate) struct ReadArchive(pub PathBuf);

impl TryFrom<(ReadArchive, CancelToken)> for Payload<Vec<u8>> {
    type Error = Failure;

    fn try_from((job, cancel): (ReadArchive, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Packaging canceled"));
        }
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = crate::platform::NofollowNonblock::from(&mut options);
        let file = options
            .open(job.0)
            .map_err(|error| Failure::message(error.to_string()))?;
        if !file
            .metadata()
            .map_err(|error| Failure::message(error.to_string()))?
            .is_file()
        {
            return Err(Failure::message("CLI archive must be a regular file"));
        }
        let mut bytes = Vec::new();
        file.take(64 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|error| Failure::message(error.to_string()))?;
        if bytes.len() > 64 * 1024 * 1024 {
            return Err(Failure::message("CLI archive exceeds 64 MiB"));
        }
        Ok(Self(bytes))
    }
}

#[derive(Component, Clone)]
pub(crate) struct Bytes(pub Vec<u8>);

impl From<Vec<u8>> for Bytes {
    fn from(value: Vec<u8>) -> Self {
        Self(value)
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::fs;
    use std::path::Path;

    use flate2::read::GzDecoder;

    use super::*;

    #[test]
    fn cli_archive_contains_one_executable_with_its_original_bytes() {
        let directory = tempfile::tempdir().unwrap();
        let binary = directory.path().join("binary");
        let archive = directory.path().join("cli.tar.gz");
        let payload = b"#!/bin/sh\nprintf 'vmux 9.0.0\\n'\n";
        fs::write(&binary, payload).unwrap();
        Payload::<()>::try_from((
            WriteArchive {
                binary,
                destination: archive.clone(),
            },
            CancelToken::none(),
        ))
        .unwrap();
        let decoder = GzDecoder::new(File::open(archive).unwrap());
        let mut archive = tar::Archive::new(decoder);
        let mut entries = archive.entries().unwrap();
        let mut entry = entries.next().unwrap().unwrap();
        assert_eq!(entry.path().unwrap().as_ref(), Path::new("vmux"));
        assert_eq!(entry.header().mode().unwrap(), 0o755);
        let mut actual = Vec::new();
        entry.read_to_end(&mut actual).unwrap();
        assert_eq!(actual, payload);
        assert!(entries.next().is_none());
    }

    #[test]
    fn fifo_executable_is_refused_before_archive_creation() {
        let directory = tempfile::tempdir().unwrap();
        let binary = directory.path().join("binary");
        let archive = directory.path().join("cli.tar.gz");
        let path = CString::new(binary.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(path.as_ptr(), 0o600) }, 0);
        assert!(
            Payload::<()>::try_from((
                WriteArchive {
                    binary,
                    destination: archive.clone(),
                },
                CancelToken::none(),
            ))
            .is_err()
        );
        assert!(!archive.exists());
    }
}
