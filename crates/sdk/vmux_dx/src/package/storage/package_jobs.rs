use std::ffi::OsString;
use std::fs::{self, OpenOptions};
use std::io::{Read, Write as _};
use std::path::PathBuf;
use std::process::{Output, Stdio};
use std::thread;
use std::time::Duration;

use bevy_ecs::prelude::Component;
use sha2::{Digest, Sha256};
use vmux_ecs::time::Clock;
use vmux_job::CancelToken;

use crate::environment::Environment;
use crate::execution::Failure;
use crate::package::storage::Payload;
use crate::temporary::Temporary;

#[derive(Component, Clone)]
#[component(immutable)]
pub(crate) struct Hash(pub PathBuf);

impl TryFrom<(Hash, CancelToken)> for Payload<String> {
    type Error = Failure;

    fn try_from((job, cancel): (Hash, CancelToken)) -> Result<Self, Failure> {
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = crate::platform::NofollowNonblock::from(&mut options);
        let mut file = options
            .open(job.0)
            .map_err(|error| Failure::message(error.to_string()))?;
        if !file
            .metadata()
            .map_err(|error| Failure::message(error.to_string()))?
            .is_file()
        {
            return Err(Failure::message(
                "Package hash input must be a regular file",
            ));
        }
        let mut hash = Sha256::new();
        let mut bytes = [0; 65536];
        loop {
            if cancel.is_canceled() {
                return Err(Failure::message("Package hashing canceled"));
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
pub(crate) struct Fingerprint(pub String);

impl From<String> for Fingerprint {
    fn from(value: String) -> Self {
        Self(value)
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
pub(crate) struct Copy {
    pub source: PathBuf,
    pub destination: PathBuf,
}

impl TryFrom<(Copy, CancelToken)> for Payload<()> {
    type Error = Failure;

    fn try_from((job, cancel): (Copy, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Package copy canceled"));
        }
        let parent = job
            .destination
            .parent()
            .ok_or_else(|| Failure::message("Missing copy parent"))?;
        fs::create_dir_all(parent).map_err(|error| Failure::message(error.to_string()))?;
        let temporary = Temporary::create(parent, ".vmux-copy").map_err(Failure::from_error)?;
        let staging = temporary.path().join("file");
        let mut source_options = OpenOptions::new();
        source_options.read(true);
        let _ = crate::platform::NofollowNonblock::from(&mut source_options);
        let mut source = source_options
            .open(job.source)
            .map_err(|error| Failure::message(error.to_string()))?;
        let metadata = source
            .metadata()
            .map_err(|error| Failure::message(error.to_string()))?;
        if !metadata.is_file() || metadata.len() > 512 * 1024 * 1024 {
            return Err(Failure::message(
                "Package copy source must be a bounded regular file",
            ));
        }
        let mut dest_options = OpenOptions::new();
        dest_options.create_new(true).write(true);
        let _ = crate::platform::CreateMode::from((
            &mut dest_options,
            crate::platform::PermissionsMode::from(&metadata).0,
        ));
        let mut destination = dest_options
            .open(&staging)
            .map_err(|error| Failure::message(error.to_string()))?;
        let mut bytes = [0; 65536];
        let mut size = 0u64;
        loop {
            if cancel.is_canceled() {
                return Err(Failure::message("Package copy canceled"));
            }
            let count = source
                .read(&mut bytes)
                .map_err(|error| Failure::message(error.to_string()))?;
            if count == 0 {
                break;
            }
            size += count as u64;
            if size > 512 * 1024 * 1024 {
                return Err(Failure::message("Package copy exceeds 512 MiB"));
            }
            destination
                .write_all(&bytes[..count])
                .map_err(|error| Failure::message(error.to_string()))?;
        }
        destination
            .set_permissions(metadata.permissions())
            .map_err(|error| Failure::message(error.to_string()))?;
        destination
            .sync_all()
            .map_err(|error| Failure::message(error.to_string()))?;
        if cancel.is_canceled() {
            return Err(Failure::message("Package copy canceled"));
        }
        fs::rename(staging, job.destination)
            .map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(()))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
pub(crate) struct Write {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub mode: u32,
}

impl TryFrom<(Write, CancelToken)> for Payload<()> {
    type Error = Failure;

    fn try_from((job, cancel): (Write, CancelToken)) -> Result<Self, Failure> {
        if cancel.is_canceled() {
            return Err(Failure::message("Package write canceled"));
        }
        if job.path.parent().is_none() {
            return Err(Failure::message("Missing write parent"));
        }
        vmux_path::AtomicFile::write_with_mode(&job.path, &job.bytes, job.mode)
            .map_err(|error| Failure::message(error.to_string()))?;
        Ok(Self(()))
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
pub(crate) struct CleanupCapture {
    pub environment: Environment,
    pub directory: PathBuf,
    pub arguments: Vec<OsString>,
}

impl TryFrom<(CleanupCapture, CancelToken)> for Payload<Output> {
    type Error = Failure;

    fn try_from((job, _cancel): (CleanupCapture, CancelToken)) -> Result<Self, Failure> {
        let mut command = job.environment.command("security", &job.directory);
        command
            .args(job.arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        let _ = crate::platform::ProcessGroupConfigured::from(&mut command);
        let mut child = command
            .spawn()
            .map_err(|error| Failure::message(error.to_string()))?;
        let clock = Clock::real();
        let deadline = clock.now() + Duration::from_secs(15);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    let _ = crate::platform::SignalGroupTerminated::from(child.id());
                    return Ok(Self(Output {
                        status,
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                    }));
                }
                Ok(None) if clock.now() < deadline => {
                    thread::sleep(Duration::from_millis(10));
                }
                result => {
                    let _ = crate::platform::SignalGroupTerminated::from(child.id());
                    let _ = child.wait();
                    return Err(Failure::message(match result {
                        Err(error) => error.to_string(),
                        _ => "Keychain cleanup timed out".into(),
                    }));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::CString;
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::sync::mpsc;

    use super::*;

    #[test]
    fn copying_a_fifo_or_symlink_refuses_without_replacing_the_destination() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source");
        let destination = directory.path().join("destination");
        let fifo = directory.path().join("fifo");
        let link = directory.path().join("link");
        fs::write(&source, b"source").unwrap();
        fs::write(&destination, b"previous").unwrap();
        symlink(&source, &link).unwrap();
        let name = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        for source in [fifo, link] {
            let (sender, receiver) = mpsc::channel();
            let destination = destination.clone();
            let worker = thread::spawn(move || {
                sender
                    .send(
                        Payload::<()>::try_from((
                            Copy {
                                source,
                                destination,
                            },
                            CancelToken::none(),
                        ))
                        .is_err(),
                    )
                    .unwrap()
            });
            assert!(
                receiver
                    .recv_timeout(Duration::from_secs(1))
                    .expect("Package copy blocked on a non-regular source")
            );
            worker.join().unwrap();
        }
        assert_eq!(fs::read(destination).unwrap(), b"previous");
    }

    #[test]
    fn copying_an_executable_replaces_atomically_and_preserves_its_permissions() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source");
        let destination = directory.path().join("destination");
        fs::write(&source, b"executable").unwrap();
        fs::set_permissions(&source, fs::Permissions::from_mode(0o751)).unwrap();
        fs::write(&destination, b"previous").unwrap();
        Payload::<()>::try_from((
            Copy {
                source,
                destination: destination.clone(),
            },
            CancelToken::none(),
        ))
        .unwrap();
        assert_eq!(fs::read(&destination).unwrap(), b"executable");
        assert_eq!(
            fs::metadata(destination).unwrap().permissions().mode() & 0o777,
            0o751
        );
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2);
    }
}
