use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use vmux_path::{AtomicPublication, BoundedRegular, SharedFileLock};

use crate::process::Lease;

#[derive(Clone, Copy)]
pub(crate) struct Timeout(Instant);

impl From<Duration> for Timeout {
    fn from(duration: Duration) -> Self {
        Self(Instant::now() + duration)
    }
}

impl Iterator for Timeout {
    type Item = ();

    fn next(&mut self) -> Option<Self::Item> {
        (Instant::now() < self.0).then_some(())
    }
}

pub(crate) struct ProcessFs(pub(crate) PathBuf);

impl From<&Path> for ProcessFs {
    fn from(directory: &Path) -> Self {
        Self(directory.to_path_buf())
    }
}

impl From<&PathBuf> for ProcessFs {
    fn from(directory: &PathBuf) -> Self {
        Self(directory.clone())
    }
}

impl TryFrom<(&ProcessFs, &Path, &str)> for ProcessFs {
    type Error = io::Error;

    fn try_from((process_fs, helper, role): (&ProcessFs, &Path, &str)) -> io::Result<Self> {
        let directory = process_fs.0.join("helpers");
        fs::create_dir_all(&directory)?;
        let name = process_fs
            .0
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Default");
        let path = directory.join(format!("Vmux VM ({name}){role}"));
        let canonical = helper.canonicalize()?;
        let source = Vec::<u8>::try_from(BoundedRegular(canonical.as_ref(), 256 * 1024 * 1024))?;
        if let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&path)
            && let Ok(opened) = file.metadata()
            && opened.file_type().is_file()
            && opened.permissions().mode() & 0o111 != 0
            && opened.len() == source.len() as u64
        {
            let mut cached = Vec::with_capacity(source.len());
            if file
                .take(source.len() as u64 + 1)
                .read_to_end(&mut cached)
                .is_ok()
                && cached == source
            {
                return Ok(Self(path));
            }
        }
        let mode = fs::metadata(helper)?.permissions().mode();
        AtomicPublication::from((path.as_ref(), source.as_ref(), mode)).result?;
        Ok(Self(path))
    }
}

impl TryFrom<&ProcessFs> for () {
    type Error = io::Error;

    fn try_from(process_fs: &ProcessFs) -> io::Result<Self> {
        let machine = Lease::try_from((process_fs.0.as_path(), "machine.lock"))?;
        let network = Lease::try_from((process_fs.0.as_path(), "network.lock"))?;
        drop(network);
        drop(machine);
        Ok(())
    }
}

pub(crate) struct RegularFile(pub(crate) PathBuf);

impl<P: Into<PathBuf>> From<P> for RegularFile {
    fn from(path: P) -> Self {
        Self(path.into())
    }
}

impl TryFrom<&RegularFile> for File {
    type Error = io::Error;

    fn try_from(regular: &RegularFile) -> io::Result<Self> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&regular.0)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "VM log path must be a regular file",
            ));
        }
        let fd = file.as_raw_fd();
        let flags = unsafe { libc::fcntl(fd, libc::F_GETFL) };
        if flags < 0 {
            return Err(io::Error::last_os_error());
        }
        if unsafe { libc::fcntl(fd, libc::F_SETFL, flags & !libc::O_NONBLOCK) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(file)
    }
}

impl TryFrom<&RegularFile> for Option<File> {
    type Error = io::Error;

    fn try_from(regular: &RegularFile) -> io::Result<Self> {
        let mut options = OpenOptions::new();
        options.read(true);
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        match options.open(&regular.0) {
            Ok(file) => {
                if !file.metadata()?.file_type().is_file() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "VM stop marker must be a regular file",
                    ));
                }
                Ok(Some(file))
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

impl TryFrom<&RegularFile> for Option<(u64, u64)> {
    type Error = io::Error;

    fn try_from(regular: &RegularFile) -> io::Result<Self> {
        match fs::symlink_metadata(&regular.0) {
            Ok(meta) if !meta.file_type().is_file() => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "VM stop marker must be a regular file",
            )),
            Ok(meta) => Ok(Some((meta.dev(), meta.ino()))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }
}

pub(crate) struct LocalCommand(pub(crate) PathBuf);

impl From<LocalCommand> for Command {
    fn from(command: LocalCommand) -> Self {
        Self::new(command.0)
    }
}

pub(crate) struct EngineLockHeld(pub(crate) bool);

impl From<&Path> for EngineLockHeld {
    fn from(path: &Path) -> Self {
        let held = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)
            .ok()
            .is_some_and(|file| {
                file.metadata().is_ok_and(|meta| meta.file_type().is_file())
                    && matches!(
                        SharedFileLock::try_from(&file).map(|_| ()),
                        Err(TryLockError::WouldBlock)
                    )
            });
        Self(held)
    }
}
