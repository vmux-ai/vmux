use std::io::{self, ErrorKind};
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
use std::os::fd::{AsRawFd, FromRawFd};
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
use std::os::unix::ffi::{OsStrExt, OsStringExt};
#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

pub(super) struct NativeDirectory {
    file: std::fs::File,
}

pub(super) struct OwnedDirectory {
    pub(super) parent: Arc<NativeDirectory>,
    pub(super) name: std::ffi::OsString,
    pub(super) directory: Arc<NativeDirectory>,
    pub(super) private: bool,
    pub(super) cleanup: Weak<Mutex<Vec<PrivateCleanup>>>,
}

pub(super) struct PrivateCleanup {
    pub(super) parent: Arc<NativeDirectory>,
    pub(super) name: std::ffi::OsString,
    pub(super) directory: Arc<NativeDirectory>,
}

impl PrivateCleanup {
    pub(super) fn cleanup(&self) -> io::Result<()> {
        let current = match self.parent.entry(&self.name) {
            Ok(current) => current,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        if !NativeDirectory::same(&current, &self.directory.file)? {
            return Err(io::Error::other(
                "private native directory ownership changed",
            ));
        }
        self.parent.remove(&self.name, true)
    }
}

pub(super) struct UnverifiedDirectory {
    pub(super) parent: Arc<NativeDirectory>,
    pub(super) name: std::ffi::OsString,
}

impl UnverifiedDirectory {
    pub(super) fn released(&self) -> io::Result<()> {
        match self.parent.entry(&self.name) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
            Ok(_) => {
                let path = self.parent.location()?.join(&self.name);
                Err(io::Error::other(format!(
                    "unverified native directory retained at {}; explicit artifact disposition is required",
                    path.display()
                )))
            }
        }
    }
}

impl Drop for OwnedDirectory {
    fn drop(&mut self) {
        if self.private
            && let Some(cleanup) = self.cleanup.upgrade()
        {
            cleanup.lock().unwrap().push(PrivateCleanup {
                parent: self.parent.clone(),
                name: self.name.clone(),
                directory: self.directory.clone(),
            });
        }
    }
}

impl OwnedDirectory {
    pub(super) fn cleanup(
        &self,
        displaced: &mut Vec<DisplacedEntry>,
        unverified: &mut Vec<UnverifiedDirectory>,
        private: &Arc<Mutex<Vec<PrivateCleanup>>>,
    ) -> io::Result<()> {
        let current = match self.parent.entry(&self.name) {
            Ok(current) => current,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        if !NativeDirectory::same(&current, &self.directory.file)? {
            return Ok(());
        }
        let slot = NativeDirectory::private(self.parent.clone(), unverified, private)?;
        let holder = std::ffi::OsString::from("entry");
        self.parent
            .move_exclusive(&self.name, &slot.directory, &holder)?;
        let entry = DisplacedEntry {
            parent: self.parent.clone(),
            name: self.name.clone(),
            slot,
            holder,
        };
        let moved = match entry.slot.directory.entry(&entry.holder) {
            Ok(moved) => moved,
            Err(error) => {
                displaced.push(entry);
                return Err(error);
            }
        };
        let same = NativeDirectory::same(&moved, &self.directory.file);
        if matches!(same, Ok(true)) {
            match entry.slot.directory.remove(&entry.holder, true) {
                Ok(()) => return Ok(()),
                Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => {}
                Err(error) => {
                    if entry.restore().is_err() {
                        displaced.push(entry);
                    }
                    return Err(error);
                }
            }
        }
        if let Err(error) = entry.restore() {
            displaced.push(entry);
            return Err(error);
        }
        same.map(|_| ())
    }
}

pub(super) struct DisplacedEntry {
    pub(super) parent: Arc<NativeDirectory>,
    pub(super) name: std::ffi::OsString,
    pub(super) slot: OwnedDirectory,
    pub(super) holder: std::ffi::OsString,
}

impl DisplacedEntry {
    pub(super) fn restore(&self) -> io::Result<()> {
        self.slot
            .directory
            .move_exclusive(&self.holder, &self.parent, &self.name)
    }
}

#[cfg(any(target_os = "macos", target_os = "ios", target_os = "linux"))]
impl NativeDirectory {
    fn fd(&self) -> libc::c_int {
        self.file.as_raw_fd()
    }

    fn name(name: &std::ffi::OsStr) -> io::Result<std::ffi::CString> {
        std::ffi::CString::new(name.as_bytes()).map_err(io::Error::other)
    }

    fn from_fd(fd: libc::c_int) -> io::Result<Arc<Self>> {
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Arc::new(Self {
            file: unsafe { std::fs::File::from_raw_fd(fd) },
        }))
    }

    fn retry_open(mut call: impl FnMut() -> libc::c_int) -> io::Result<libc::c_int> {
        loop {
            let fd = call();
            if fd >= 0 {
                return Ok(fd);
            }
            let error = io::Error::last_os_error();
            if error.kind() != ErrorKind::Interrupted {
                return Err(error);
            }
        }
    }

    pub(super) fn open(path: &Path) -> io::Result<Arc<Self>> {
        let path = Self::name(path.as_os_str())?;
        let fd = Self::retry_open(|| unsafe {
            libc::open(
                path.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_CLOEXEC,
            )
        })?;
        Self::from_fd(fd)
    }

    pub(super) fn child(&self, name: &std::ffi::OsStr, scoped: bool) -> io::Result<Arc<Self>> {
        let name = Self::name(name)?;
        let flags = libc::O_RDONLY
            | libc::O_DIRECTORY
            | libc::O_CLOEXEC
            | if scoped { libc::O_NOFOLLOW } else { 0 };
        let fd = Self::retry_open(|| unsafe { libc::openat(self.fd(), name.as_ptr(), flags) })?;
        Self::from_fd(fd)
    }

    pub(super) fn entry(&self, name: &std::ffi::OsStr) -> io::Result<std::fs::File> {
        let name = Self::name(name)?;
        #[cfg(target_os = "linux")]
        let flags = libc::O_PATH | libc::O_NOFOLLOW | libc::O_CLOEXEC;
        #[cfg(not(target_os = "linux"))]
        let flags = libc::O_RDONLY | libc::O_SYMLINK | libc::O_NONBLOCK | libc::O_CLOEXEC;
        let fd = Self::retry_open(|| unsafe { libc::openat(self.fd(), name.as_ptr(), flags) })?;
        Ok(unsafe { std::fs::File::from_raw_fd(fd) })
    }

    pub(super) fn private(
        parent: Arc<Self>,
        unverified: &mut Vec<UnverifiedDirectory>,
        private: &Arc<Mutex<Vec<PrivateCleanup>>>,
    ) -> io::Result<OwnedDirectory> {
        for _ in 0..8 {
            let name =
                std::ffi::OsString::from(format!(".vmux-link-{}", uuid::Uuid::new_v4().simple()));
            let encoded = Self::name(&name)?;
            if unsafe { libc::mkdirat(parent.fd(), encoded.as_ptr(), 0o700) } != 0 {
                let error = io::Error::last_os_error();
                if error.kind() == ErrorKind::AlreadyExists {
                    continue;
                }
                return Err(error);
            }
            unverified.push(UnverifiedDirectory {
                parent: parent.clone(),
                name: name.clone(),
            });
            let directory = parent.child(&name, true)?;
            unverified.pop();
            return Ok(OwnedDirectory {
                parent,
                name,
                directory,
                private: true,
                cleanup: Arc::downgrade(private),
            });
        }
        Err(io::Error::other(
            "native link staging collisions exceeded limit",
        ))
    }

    pub(super) fn move_exclusive(
        &self,
        name: &std::ffi::OsStr,
        target: &Self,
        destination: &std::ffi::OsStr,
    ) -> io::Result<()> {
        let name = Self::name(name)?;
        let destination = Self::name(destination)?;
        #[cfg(target_os = "linux")]
        let result = unsafe {
            libc::renameat2(
                self.fd(),
                name.as_ptr(),
                target.fd(),
                destination.as_ptr(),
                libc::RENAME_NOREPLACE,
            )
        };
        #[cfg(not(target_os = "linux"))]
        let result = unsafe {
            libc::renameatx_np(
                self.fd(),
                name.as_ptr(),
                target.fd(),
                destination.as_ptr(),
                libc::RENAME_EXCL,
            )
        };
        if result != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn remove(&self, name: &std::ffi::OsStr, directory: bool) -> io::Result<()> {
        let name = Self::name(name)?;
        if unsafe {
            libc::unlinkat(
                self.fd(),
                name.as_ptr(),
                if directory { libc::AT_REMOVEDIR } else { 0 },
            )
        } != 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn read_link(&self, name: &std::ffi::OsStr) -> io::Result<PathBuf> {
        let name = Self::name(name)?;
        let mut bytes = vec![0u8; 8192];
        let length = unsafe {
            libc::readlinkat(
                self.fd(),
                name.as_ptr(),
                bytes.as_mut_ptr().cast(),
                bytes.len(),
            )
        };
        if length < 0 {
            return Err(io::Error::last_os_error());
        }
        if length as usize == bytes.len() {
            return Err(io::Error::other("native link exceeds8192 bytes"));
        }
        bytes.truncate(length as usize);
        Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
    }

    pub(super) fn location(&self) -> io::Result<PathBuf> {
        #[cfg(target_os = "linux")]
        {
            std::fs::read_link(format!("/proc/self/fd/{}", self.fd()))
        }
        #[cfg(not(target_os = "linux"))]
        {
            let mut bytes = vec![0u8; libc::PATH_MAX as usize];
            if unsafe { libc::fcntl(self.fd(), libc::F_GETPATH, bytes.as_mut_ptr()) } != 0 {
                return Err(io::Error::last_os_error());
            }
            let length = bytes
                .iter()
                .position(|byte| *byte == 0)
                .ok_or_else(|| io::Error::other("native directory path exceeds limit"))?;
            bytes.truncate(length);
            Ok(PathBuf::from(std::ffi::OsString::from_vec(bytes)))
        }
    }

    pub(super) fn same(left: &std::fs::File, right: &std::fs::File) -> io::Result<bool> {
        let left = left.metadata()?;
        let right = right.metadata()?;
        Ok(left.dev() == right.dev() && left.ino() == right.ino())
    }

    pub(super) fn link(&self, source: &Path, name: &std::ffi::OsStr) -> io::Result<()> {
        let source = Self::name(source.as_os_str())?;
        let name = Self::name(name)?;
        if unsafe { libc::symlinkat(source.as_ptr(), self.fd(), name.as_ptr()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", target_os = "ios", target_os = "linux")))]
impl NativeDirectory {
    fn unsupported() -> io::Error {
        io::Error::new(
            ErrorKind::Unsupported,
            "descriptor-scoped link operations are unsupported",
        )
    }
    pub(super) fn open(_: &Path) -> io::Result<Arc<Self>> {
        Err(Self::unsupported())
    }
    pub(super) fn child(&self, _: &std::ffi::OsStr, _: bool) -> io::Result<Arc<Self>> {
        Err(Self::unsupported())
    }
    pub(super) fn entry(&self, _: &std::ffi::OsStr) -> io::Result<std::fs::File> {
        Err(Self::unsupported())
    }
    pub(super) fn private(
        _: Arc<Self>,
        _: &mut Vec<UnverifiedDirectory>,
        _: &Arc<Mutex<Vec<PrivateCleanup>>>,
    ) -> io::Result<OwnedDirectory> {
        Err(Self::unsupported())
    }
    pub(super) fn move_exclusive(
        &self,
        _: &std::ffi::OsStr,
        _: &Self,
        _: &std::ffi::OsStr,
    ) -> io::Result<()> {
        Err(Self::unsupported())
    }
    pub(super) fn remove(&self, _: &std::ffi::OsStr, _: bool) -> io::Result<()> {
        Err(Self::unsupported())
    }
    pub(super) fn read_link(&self, _: &std::ffi::OsStr) -> io::Result<PathBuf> {
        Err(Self::unsupported())
    }
    pub(super) fn location(&self) -> io::Result<PathBuf> {
        Err(Self::unsupported())
    }
    pub(super) fn same(_: &std::fs::File, _: &std::fs::File) -> io::Result<bool> {
        Err(Self::unsupported())
    }
    pub(super) fn link(&self, _: &Path, _: &std::ffi::OsStr) -> io::Result<()> {
        Err(Self::unsupported())
    }
}
