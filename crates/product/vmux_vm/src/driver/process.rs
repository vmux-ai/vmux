use std::fs::{File, OpenOptions, TryLockError};
use std::io::{self, Read};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use crate::Settings;

pub(crate) struct ProcessFsDriver;

impl ProcessFsDriver {
    pub(crate) fn named_helper(
        helper: &Path,
        settings: &Settings,
        role: &str,
    ) -> io::Result<PathBuf> {
        let directory = settings.directory.join("helpers");
        std::fs::create_dir_all(&directory)?;
        let name = settings
            .directory
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Default");
        let path = directory.join(format!("Vmux VM ({name}){role}"));
        let source = std::fs::read(helper)?;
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
        let mode = std::fs::metadata(helper)?.permissions().mode();
        vmux_path::AtomicFile::write_with_mode(&path, &source, mode)?;
        Ok(path)
    }

    pub(crate) fn open_regular_append(path: &Path) -> io::Result<File> {
        let file = OpenOptions::new()
            .create(true)
            .append(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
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

    pub(crate) fn open_regular_optional(path: &Path) -> io::Result<Option<File>> {
        let mut options = OpenOptions::new();
        options.read(true);
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        match options.open(path) {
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

    pub(crate) fn regular_dev_ino(path: &Path) -> io::Result<Option<(u64, u64)>> {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if !meta.file_type().is_file() => Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "VM stop marker must be a regular file",
            )),
            Ok(meta) => Ok(Some((meta.dev(), meta.ino()))),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error),
        }
    }

    pub(crate) fn read_regular_bounded(path: &Path, max_bytes: u64) -> io::Result<Vec<u8>> {
        let meta = std::fs::symlink_metadata(path)?;
        if meta.file_type().is_symlink() || !meta.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "VM state path must be a regular file",
            ));
        }
        if meta.len() > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "VM state file exceeds size limit",
            ));
        }
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(path)?;
        let opened = file.metadata()?;
        if !opened.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "VM state path must be a regular file",
            ));
        }
        if opened.len() > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "VM state file exceeds size limit",
            ));
        }
        let mut bytes = Vec::with_capacity(opened.len() as usize);
        file.take(max_bytes + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > max_bytes {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "VM state file exceeds size limit",
            ));
        }
        Ok(bytes)
    }

    pub(crate) fn open_lease(directory: &Path, name: &str) -> io::Result<File> {
        let file = OpenOptions::new()
            .create(true)
            .read(true)
            .write(true)
            .truncate(false)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(directory.join(name))?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "VM lease path must be a regular file",
            ));
        }
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::WouldBlock) => {
                    return Err(io::Error::from(io::ErrorKind::WouldBlock));
                }
                Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
    }

    pub(crate) fn is_lease_locked(directory: &Path, name: &str) -> bool {
        let Ok(file) = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
            .open(directory.join(name))
        else {
            return false;
        };
        if !file.metadata().is_ok_and(|meta| meta.file_type().is_file()) {
            return false;
        }
        loop {
            match file.try_lock_shared() {
                Ok(()) => return false,
                Err(TryLockError::WouldBlock) => return true,
                Err(TryLockError::Error(error)) if error.kind() == io::ErrorKind::Interrupted => {}
                Err(TryLockError::Error(_)) => return false,
            }
        }
    }

    pub(crate) fn retired(directory: &Path) -> io::Result<()> {
        let machine = Self::open_lease(directory, "machine.lock")?;
        let network = Self::open_lease(directory, "network.lock")?;
        let _ = network.unlock();
        let _ = machine.unlock();
        Ok(())
    }

    pub(crate) fn reserve_loopback_port() -> io::Result<u16> {
        Ok(std::net::TcpListener::bind("127.0.0.1:0")?
            .local_addr()?
            .port())
    }
}
