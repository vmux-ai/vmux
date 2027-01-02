use std::ffi::{CStr, CString};
use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::os::fd::{AsRawFd, FromRawFd};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Component, Path};
use std::process;
use std::time::{SystemTime, UNIX_EPOCH};

use vmux_path::{FileModeSet, TempSequence};

use crate::Settings;

pub(crate) struct Root(File);

impl TryFrom<&Settings> for Root {
    type Error = io::Error;

    fn try_from(settings: &Settings) -> io::Result<Self> {
        Self::try_from(settings.directory.as_path())
    }
}

impl TryFrom<&Path> for Root {
    type Error = io::Error;

    fn try_from(directory: &Path) -> io::Result<Self> {
        let directory = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC)
            .open(directory)?;
        Self::try_from((&Self(directory), c"rootfs", false))
    }
}

impl TryFrom<(&Root, &CStr, bool)> for Root {
    type Error = io::Error;

    fn try_from((parent, name, create): (&Root, &CStr, bool)) -> io::Result<Self> {
        if create && unsafe { libc::mkdirat(parent.0.as_raw_fd(), name.as_ptr(), 0o755) } < 0 {
            let error = io::Error::last_os_error();
            if error.kind() != io::ErrorKind::AlreadyExists {
                return Err(error);
            }
        }
        let fd = unsafe {
            libc::openat(
                parent.0.as_raw_fd(),
                name.as_ptr(),
                libc::O_RDONLY | libc::O_DIRECTORY | libc::O_NOFOLLOW | libc::O_CLOEXEC,
            )
        };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(unsafe { File::from_raw_fd(fd) }))
    }
}

impl TryFrom<(&Root, &str, u32)> for Root {
    type Error = io::Error;

    fn try_from((root, path, mode): (&Root, &str, u32)) -> io::Result<Self> {
        let mut directory = Self(root.0.try_clone()?);
        for part in Path::new(path).components() {
            let Component::Normal(part) = part else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid guest path",
                ));
            };
            let name = CString::new(part.as_bytes()).map_err(io::Error::other)?;
            directory = Self::try_from((&directory, name.as_c_str(), true))?;
        }
        FileModeSet::try_from((&directory.0, mode)).map(|_| ())?;
        Ok(directory)
    }
}

impl TryFrom<(&Root, &str, &[u8], u32)> for Root {
    type Error = io::Error;

    fn try_from((root, path, bytes, mode): (&Root, &str, &[u8], u32)) -> io::Result<Self> {
        let path = Path::new(path);
        let mut directory = Self(root.0.try_clone()?);
        for part in path
            .parent()
            .ok_or_else(|| io::Error::other("missing guest parent"))?
            .components()
        {
            let Component::Normal(part) = part else {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "invalid guest path",
                ));
            };
            let name = CString::new(part.as_bytes()).map_err(io::Error::other)?;
            directory = Self::try_from((&directory, name.as_c_str(), true))?;
        }
        let name = path
            .file_name()
            .ok_or_else(|| io::Error::other("missing guest filename"))?;
        let name = CString::new(name.as_bytes()).map_err(io::Error::other)?;
        let staged = StagedWrite::try_from((directory.0, name.as_c_str(), bytes, mode))?;
        Ok(Self(staged.0))
    }
}

struct StagedWrite(File);

impl TryFrom<(File, &CStr, &[u8], u32)> for StagedWrite {
    type Error = io::Error;

    fn try_from((directory, name, bytes, mode): (File, &CStr, &[u8], u32)) -> io::Result<Self> {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(io::Error::other)?
            .as_nanos();
        let (temporary, fd) = {
            let mut created = None;
            for _ in 0..16 {
                let seq = TempSequence::from(()).0;
                let candidate = CString::new(format!(".vmux-{}-{nonce}-{seq}", process::id()))
                    .map_err(io::Error::other)?;
                let fd = unsafe {
                    libc::openat(
                        directory.as_raw_fd(),
                        candidate.as_ptr(),
                        libc::O_WRONLY
                            | libc::O_CREAT
                            | libc::O_EXCL
                            | libc::O_NOFOLLOW
                            | libc::O_CLOEXEC,
                        0o600,
                    )
                };
                if fd >= 0 {
                    created = Some((candidate, fd));
                    break;
                }
                let error = io::Error::last_os_error();
                if error.kind() != io::ErrorKind::AlreadyExists {
                    return Err(error);
                }
            }
            created.ok_or_else(|| io::Error::new(io::ErrorKind::AlreadyExists, "temp collision"))?
        };
        let mut file = unsafe { File::from_raw_fd(fd) };
        let result = (|| {
            file.write_all(bytes)?;
            FileModeSet::try_from((&file, mode)).map(|_| ())?;
            file.sync_all()?;
            if unsafe {
                libc::renameat(
                    directory.as_raw_fd(),
                    temporary.as_ptr(),
                    directory.as_raw_fd(),
                    name.as_ptr(),
                )
            } < 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        })();
        if result.is_err() {
            unsafe { libc::unlinkat(directory.as_raw_fd(), temporary.as_ptr(), 0) };
        }
        result.map(|()| Self(directory))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    #[test]
    fn guest_leaf_links_are_replaced_without_modifying_host_targets() {
        let directory = vmux_test::TempDir::new("vm").unwrap();
        let settings = Settings::from((directory.path().join("engine"), directory.path()));
        let rootfs = crate::SettingsPaths::from(&settings).rootfs;
        fs::create_dir_all(rootfs.join("sbin")).unwrap();
        let victim = directory.path().join("victim");
        fs::write(&victim, b"host content").unwrap();
        let target = rootfs.join("sbin/vmux-init");
        symlink(&victim, &target).unwrap();
        let root = Root::try_from(&settings).unwrap();
        Root::try_from((&root, "sbin/vmux-init", b"guest init".as_slice(), 0o755)).unwrap();
        assert_eq!(fs::read(&victim).unwrap(), b"host content");
        assert_eq!(fs::read(&target).unwrap(), b"guest init");
        assert!(!fs::symlink_metadata(target).unwrap().is_symlink());
    }

    #[test]
    fn guest_parent_and_root_links_cannot_redirect_host_preparation() {
        for redirect_root in [false, true] {
            let directory = vmux_test::TempDir::new("vm").unwrap();
            let settings = Settings::from((directory.path().join("engine"), directory.path()));
            fs::create_dir_all(&settings.directory).unwrap();
            let outside = directory.path().join("outside");
            fs::create_dir(&outside).unwrap();
            let victim = outside.join("authorized_keys");
            fs::write(&victim, b"host keys").unwrap();
            let rootfs = crate::SettingsPaths::from(&settings).rootfs;
            if redirect_root {
                symlink(&outside, rootfs).unwrap();
                assert!(Root::try_from(&settings).is_err());
            } else {
                fs::create_dir_all(rootfs.join("root")).unwrap();
                symlink(&outside, rootfs.join("root/.ssh")).unwrap();
                let root = Root::try_from(&settings).unwrap();
                assert!(
                    Root::try_from((
                        &root,
                        "root/.ssh/authorized_keys",
                        b"guest keys".as_slice(),
                        0o600,
                    ))
                    .is_err()
                );
                assert!(Root::try_from((&root, "root/.ssh", 0o700)).is_err());
            }
            assert_eq!(fs::read(victim).unwrap(), b"host keys");
        }
    }
}
