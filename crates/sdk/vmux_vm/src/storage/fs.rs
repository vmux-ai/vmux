use std::ffi::OsStr;
use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::net::TcpListener;
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use vmux_path::{AtomicFile, BoundedFile, FileLock};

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

pub(crate) struct ProcessFs(PathBuf);

impl ProcessFs {
    pub(crate) fn new(directory: impl Into<PathBuf>) -> Self {
        Self(directory.into())
    }

    pub(crate) fn named_helper(&self, helper: &Path, role: &str) -> io::Result<PathBuf> {
        let directory = self.0.join("helpers");
        fs::create_dir_all(&directory)?;
        let name = self
            .0
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Default");
        let path = directory.join(format!("Vmux VM ({name}){role}"));
        let canonical = helper.canonicalize()?;
        let source = BoundedFile::read_regular(&canonical, 256 * 1024 * 1024)?;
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
                return Ok(path);
            }
        }
        let mode = fs::metadata(helper)?.permissions().mode();
        AtomicFile::write_with_mode(&path, &source, mode)?;
        Ok(path)
    }

    pub(crate) fn open_lease(&self, name: &str) -> io::Result<File> {
        if !self.0.exists() {
            return Err(io::Error::from(io::ErrorKind::NotFound));
        }
        let file = FileLock::open_regular(self.0.join(name))?;
        match FileLock::try_lock_exclusive(&file) {
            Ok(()) => Ok(file),
            Err(TryLockError::WouldBlock) => Err(io::Error::from(io::ErrorKind::WouldBlock)),
            Err(TryLockError::Error(error)) => Err(error),
        }
    }

    pub(crate) fn is_lease_locked(&self, name: &str) -> bool {
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(self.0.join(name))
        else {
            return false;
        };
        if !file.metadata().is_ok_and(|meta| meta.file_type().is_file()) {
            return false;
        }
        matches!(
            FileLock::try_lock_shared(&file),
            Err(TryLockError::WouldBlock)
        )
    }

    pub(crate) fn retired(&self) -> io::Result<()> {
        let machine = self.open_lease("machine.lock")?;
        let network = self.open_lease("network.lock")?;
        let _ = network.unlock();
        let _ = machine.unlock();
        Ok(())
    }

    pub(crate) fn reserve_loopback_port() -> io::Result<u16> {
        Ok(TcpListener::bind("127.0.0.1:0")?.local_addr()?.port())
    }
}

pub(crate) struct LocalCommand(Command);

impl LocalCommand {
    pub(crate) fn command(program: impl AsRef<OsStr>) -> Command {
        Self(Command::new(program)).0
    }
}

pub(crate) struct RegularFile(PathBuf);

impl RegularFile {
    pub(crate) fn new(path: impl Into<PathBuf>) -> Self {
        Self(path.into())
    }

    pub(crate) fn open_append(&self) -> io::Result<File> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(&self.0)?;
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

    pub(crate) fn open_optional(&self) -> io::Result<Option<File>> {
        let mut options = OpenOptions::new();
        options.read(true);
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        match options.open(&self.0) {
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

    pub(crate) fn dev_ino(&self) -> io::Result<Option<(u64, u64)>> {
        match fs::symlink_metadata(&self.0) {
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
