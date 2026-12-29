use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, ErrorKind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError, Weak};

use super::paths::{LinkMatch, LinkPaths};
use super::{PathChanged, PathReceipt, PathReceiptOps};
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
use crate::platform::OpenedDirectory;
use crate::platform::{
    DirectoryLocation, ExclusiveRenameAt, OpenedChildDirectory, OpenedEntry, PrivateSubdirCreated,
    SameFile, SymlinkedAt, UnlinkedAt,
};

pub(super) struct NativeDirectory {
    pub(super) file: File,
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
            cleanup
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .push(PrivateCleanup {
                    parent: self.parent.clone(),
                    name: self.name.clone(),
                    directory: self.directory.clone(),
                });
        }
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

    pub(super) fn remove_verified(
        receipt: &PathReceipt,
        pair: &LinkPaths,
        parent: Arc<NativeDirectory>,
        name: OsString,
        original: File,
        cancel: &vmux_job::CancelToken,
    ) -> Result<PathChanged, String> {
        let slot = PathReceiptOps(receipt)
            .private(parent.clone())
            .map_err(|error| error.to_string())?;
        let holder = OsString::from("entry");
        match parent.move_exclusive(&name, &slot.directory, &holder) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(PathChanged(false)),
            Err(error) => return Err(error.to_string()),
        }
        let entry = Self {
            parent: parent.clone(),
            name,
            slot,
            holder,
        };
        let owned = (|| -> Result<bool, String> {
            let moved = entry
                .slot
                .directory
                .entry(&entry.holder)
                .map_err(|error| error.to_string())?;
            let same =
                NativeDirectory::same(&original, &moved).map_err(|error| error.to_string())?;
            Ok(same
                && bool::try_from(LinkMatch {
                    directory: &entry.slot.directory,
                    name: &entry.holder,
                    original_parent: &parent,
                    source: &pair.source,
                })?)
        })();
        if matches!(owned, Ok(true)) && !cancel.is_canceled() {
            match entry.slot.directory.remove(&entry.holder, false) {
                Ok(()) => {
                    PathReceiptOps(receipt).record();
                    return Ok(PathChanged(true));
                }
                Err(error) => {
                    PathReceiptOps(receipt).displaced(entry);
                    return Err(error.to_string());
                }
            }
        }
        if let Err(error) = entry.restore() {
            let retained = entry
                .slot
                .directory
                .location()
                .unwrap_or_else(|_| pair.target.clone());
            PathReceiptOps(receipt).displaced(entry);
            return Err(format!(
                "link replacement retained at {}: {error}",
                retained.display()
            ));
        }
        owned?;
        if cancel.is_canceled() {
            return Err("link removal canceled".into());
        }
        Ok(PathChanged(false))
    }
}

impl TryFrom<(&NativeDirectory, &OsStr, bool)> for NativeDirectory {
    type Error = io::Error;

    fn try_from((parent, name, scoped): (&NativeDirectory, &OsStr, bool)) -> io::Result<Self> {
        Ok(Self {
            file: OpenedChildDirectory::try_from((&parent.file, name, scoped))?.0,
        })
    }
}

impl NativeDirectory {
    #[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
    pub(super) fn open(path: &Path) -> io::Result<Arc<Self>> {
        Ok(Arc::new(Self {
            file: OpenedDirectory::try_from(path)?.0,
        }))
    }

    pub(super) fn entry(&self, name: &OsStr) -> io::Result<File> {
        OpenedEntry::try_from((&self.file, name)).map(|entry| entry.0)
    }

    pub(super) fn private(
        parent: Arc<Self>,
        unverified: &mut Vec<UnverifiedDirectory>,
        private: &Arc<Mutex<Vec<PrivateCleanup>>>,
    ) -> io::Result<OwnedDirectory> {
        for _ in 0..8 {
            let name = OsString::from(format!(".vmux-link-{}", uuid::Uuid::new_v4().simple()));
            match PrivateSubdirCreated::try_from((&parent.file, name.as_os_str())) {
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
            unverified.push(UnverifiedDirectory {
                parent: parent.clone(),
                name: name.clone(),
            });
            let directory = Arc::new(Self::try_from((&*parent, name.as_os_str(), true))?);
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
        ExclusiveRenameAt::try_from((&self.file, name, &target.file, destination)).map(|_| ())
    }

    pub(super) fn remove(&self, name: &OsStr, directory: bool) -> io::Result<()> {
        UnlinkedAt::try_from((&self.file, name, directory)).map(|_| ())
    }

    pub(super) fn location(&self) -> io::Result<PathBuf> {
        DirectoryLocation::try_from(&self.file).map(|location| location.0)
    }

    pub(super) fn same(left: &File, right: &File) -> io::Result<bool> {
        SameFile::try_from((left, right)).map(|same| same.0)
    }

    pub(super) fn link(&self, source: &Path, name: &OsStr) -> io::Result<()> {
        SymlinkedAt::try_from((&self.file, source, name)).map(|_| ())
    }
}
