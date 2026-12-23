use std::fs::{self, OpenOptions};
use std::io::{Read, Write as _};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;

use bevy_ecs::prelude::Component;
use sha2::{Digest, Sha256};
use vmux_ecs::time::Clock;
use vmux_job::Job;
use vmux_job::blocking::{CancelToken, Lane};

use crate::environment::Environment;
use crate::execution::Failure;
use crate::platform::{DxPlatform, Host};
use crate::storage_runtime::jobs::{Done, StorageJob, ToolOutput};
use crate::temporary::Temporary;

#[derive(Component, Clone)]
#[component(immutable)]
pub(crate) struct Hash(pub PathBuf);

impl StorageJob for Hash {
    type Data = Fingerprint;
}

impl Job for Hash {
    type Output = Result<Fingerprint, Failure>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        let mut options = OpenOptions::new();
        options.read(true);
        Host::apply_nofollow_nonblock(&mut options);
        let mut file = options
            .open(self.0)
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
        Ok(Fingerprint(format!("{:x}", hash.finalize())))
    }
}

#[derive(Component, Clone)]
pub(crate) struct Fingerprint(pub String);

#[derive(Component, Clone)]
#[component(immutable)]
pub(crate) struct Copy {
    pub source: PathBuf,
    pub destination: PathBuf,
}

impl StorageJob for Copy {
    type Data = Done;
}

impl Job for Copy {
    type Output = Result<Done, Failure>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err(Failure::message("Package copy canceled"));
        }
        let parent = self
            .destination
            .parent()
            .ok_or_else(|| Failure::message("Missing copy parent"))?;
        fs::create_dir_all(parent).map_err(|error| Failure::message(error.to_string()))?;
        let temporary = Temporary::create(parent, ".vmux-copy").map_err(Failure::from_error)?;
        let staging = temporary.path().join("file");
        let mut source_options = OpenOptions::new();
        source_options.read(true);
        Host::apply_nofollow_nonblock(&mut source_options);
        let mut source = source_options
            .open(self.source)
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
        Host::apply_create_mode(&mut dest_options, Host::permissions_mode(&metadata));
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
        fs::rename(staging, self.destination)
            .map_err(|error| Failure::message(error.to_string()))?;
        Ok(Done)
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
pub(crate) struct Write {
    pub path: PathBuf,
    pub bytes: Vec<u8>,
    pub mode: u32,
}

impl StorageJob for Write {
    type Data = Done;
}

impl Job for Write {
    type Output = Result<Done, Failure>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err(Failure::message("Package write canceled"));
        }
        if self.path.parent().is_none() {
            return Err(Failure::message("Missing write parent"));
        }
        vmux_path::AtomicFile::write_with_mode(&self.path, &self.bytes, self.mode)
            .map_err(|error| Failure::message(error.to_string()))?;
        Ok(Done)
    }
}

#[derive(Component, Clone)]
#[component(immutable)]
pub(crate) struct CleanupCapture {
    pub environment: Environment,
    pub directory: PathBuf,
    pub arguments: Vec<std::ffi::OsString>,
}

impl StorageJob for CleanupCapture {
    type Data = ToolOutput;
}

impl Job for CleanupCapture {
    type Output = Result<ToolOutput, Failure>;

    fn lane(&self) -> Lane {
        Lane::Process
    }

    fn run(self) -> Self::Output {
        let mut command = self.environment.command("security", &self.directory);
        command
            .args(self.arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        Host::configure_process_group(&mut command);
        let mut child = command
            .spawn()
            .map_err(|error| Failure::message(error.to_string()))?;
        let clock = Clock::real();
        let deadline = clock.now() + Duration::from_secs(15);
        loop {
            match child.try_wait() {
                Ok(Some(status)) => {
                    Host::terminate_signal_group(child.id());
                    return Ok(ToolOutput(std::process::Output {
                        status,
                        stdout: Vec::new(),
                        stderr: Vec::new(),
                    }));
                }
                Ok(None) if clock.now() < deadline => {
                    std::thread::sleep(Duration::from_millis(10));
                }
                result => {
                    Host::terminate_signal_group(child.id());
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

pub(crate) struct Scoped<J: StorageJob>(pub J);

impl<J: StorageJob> Clone for Scoped<J> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<J: StorageJob> Job for Scoped<J> {
    type Output = Result<J::Data, Failure>;

    fn lane(&self) -> Lane {
        self.0.lane()
    }

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        self.0.run_with_cancel(cancel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn copying_a_fifo_or_symlink_refuses_without_replacing_the_destination() {
        let directory = tempfile::tempdir().unwrap();
        let source = directory.path().join("source");
        let destination = directory.path().join("destination");
        let fifo = directory.path().join("fifo");
        let link = directory.path().join("link");
        fs::write(&source, b"source").unwrap();
        fs::write(&destination, b"previous").unwrap();
        std::os::unix::fs::symlink(&source, &link).unwrap();
        let name = std::ffi::CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
        for source in [fifo, link] {
            let (sender, receiver) = std::sync::mpsc::channel();
            let destination = destination.clone();
            let worker = std::thread::spawn(move || {
                sender
                    .send(
                        Copy {
                            source,
                            destination,
                        }
                        .run()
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
        Copy {
            source,
            destination: destination.clone(),
        }
        .run()
        .unwrap();
        assert_eq!(fs::read(&destination).unwrap(), b"executable");
        assert_eq!(
            fs::metadata(destination).unwrap().permissions().mode() & 0o777,
            0o751
        );
        assert_eq!(fs::read_dir(directory.path()).unwrap().count(), 2);
    }
}
