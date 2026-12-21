use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

use crate::platform::{Host, ToolPlatform};

pub(super) struct NativeDirectory {
    file: File,
}

pub(super) struct OwnedDirectory {
    pub(super) parent: Arc<NativeDirectory>,
    pub(super) name: OsString,
    pub(super) directory: Arc<NativeDirectory>,
    pub(super) private: bool,
    pub(super) cleanup: Weak<Mutex<Vec<PrivateCleanup>>>,
}

pub(super) struct PrivateCleanup {
    pub(super) parent: Arc<NativeDirectory>,
    pub(super) name: OsString,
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
    pub(super) name: OsString,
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
        let holder = OsString::from("entry");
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
    pub(super) name: OsString,
    pub(super) slot: OwnedDirectory,
    pub(super) holder: OsString,
}

impl DisplacedEntry {
    pub(super) fn restore(&self) -> io::Result<()> {
        self.slot
            .directory
            .move_exclusive(&self.holder, &self.parent, &self.name)
    }
}

impl NativeDirectory {
    pub(super) fn open(path: &Path) -> io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            file: Host::open_directory(path)?,
        }))
    }

    pub(super) fn child(&self, name: &OsStr, scoped: bool) -> io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            file: Host::open_child_directory(&self.file, name, scoped)?,
        }))
    }

    pub(super) fn entry(&self, name: &OsStr) -> io::Result<File> {
        Host::open_entry(&self.file, name)
    }

    pub(super) fn private(
        parent: Arc<Self>,
        unverified: &mut Vec<UnverifiedDirectory>,
        private: &Arc<Mutex<Vec<PrivateCleanup>>>,
    ) -> io::Result<OwnedDirectory> {
        for _ in 0..8 {
            let name = OsString::from(format!(".vmux-link-{}", uuid::Uuid::new_v4().simple()));
            match Host::create_private_subdir(&parent.file, &name) {
                Ok(()) => {}
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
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
        name: &OsStr,
        target: &Self,
        destination: &OsStr,
    ) -> io::Result<()> {
        Host::rename_exclusive_at(&self.file, name, &target.file, destination)
    }

    pub(super) fn remove(&self, name: &OsStr, directory: bool) -> io::Result<()> {
        Host::unlink_at(&self.file, name, directory)
    }

    pub(super) fn read_link(&self, name: &OsStr) -> io::Result<PathBuf> {
        Host::read_link_at(&self.file, name)
    }

    pub(super) fn location(&self) -> io::Result<PathBuf> {
        Host::directory_location(&self.file)
    }

    pub(super) fn same(left: &File, right: &File) -> io::Result<bool> {
        Host::same_file(left, right)
    }

    pub(super) fn link(&self, source: &Path, name: &OsStr) -> io::Result<()> {
        Host::symlink_at(&self.file, source, name)
    }
}
