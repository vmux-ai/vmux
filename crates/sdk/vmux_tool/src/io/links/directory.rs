use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, ErrorKind};
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
use std::path::Path;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Weak};

use super::paths::{LinkMatch, LinkPaths};
use super::{PathChanged, PathReceipt, Receipt};
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
use crate::platform::OpenedDirectory;
use crate::platform::{
    DirectoryLocation, ExclusiveRenameAt, OpenedChildDirectory, OpenedEntry, PrivateSubdirCreated,
    SameFile, UnlinkedAt,
};

#[derive(Clone)]
pub(super) struct NativeDirectory {
    pub(super) file: Arc<File>,
}

pub(super) struct OwnedDirectory {
    pub(super) parent: NativeDirectory,
    pub(super) name: OsString,
    pub(super) directory: NativeDirectory,
    pub(super) private: bool,
    pub(super) cleanup: Weak<Receipt>,
}

pub(super) struct PrivateCleanup {
    pub(super) parent: NativeDirectory,
    pub(super) name: OsString,
    pub(super) directory: NativeDirectory,
}

impl TryFrom<&PrivateCleanup> for () {
    type Error = io::Error;

    fn try_from(cleanup: &PrivateCleanup) -> io::Result<Self> {
        let current = match OpenedEntry::try_from((&*cleanup.parent.file, cleanup.name.as_os_str()))
        {
            Ok(current) => current.0,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        if !SameFile::try_from((&current, &*cleanup.directory.file))?.0 {
            return Err(io::Error::other(
                "private native directory ownership changed",
            ));
        }
        UnlinkedAt::try_from((&*cleanup.parent.file, cleanup.name.as_os_str(), true)).map(|_| ())
    }
}

pub(super) struct UnverifiedDirectory {
    pub(super) parent: NativeDirectory,
    pub(super) name: OsString,
}

impl TryFrom<&UnverifiedDirectory> for () {
    type Error = io::Error;

    fn try_from(directory: &UnverifiedDirectory) -> io::Result<Self> {
        match OpenedEntry::try_from((&*directory.parent.file, directory.name.as_os_str())) {
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(()),
            Err(error) => Err(error),
            Ok(_) => {
                let path = DirectoryLocation::try_from(&*directory.parent.file)?
                    .0
                    .join(&directory.name);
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
            && let Some(receipt) = self.cleanup.upgrade()
        {
            receipt.private_len.fetch_add(1, Ordering::AcqRel);
            if receipt
                .private_tx
                .send(PrivateCleanup {
                    parent: self.parent.clone(),
                    name: self.name.clone(),
                    directory: self.directory.clone(),
                })
                .is_err()
            {
                receipt.private_len.fetch_sub(1, Ordering::AcqRel);
            }
        }
    }
}

pub(super) struct DisplacedEntry {
    pub(super) parent: NativeDirectory,
    pub(super) name: OsString,
    pub(super) slot: OwnedDirectory,
    pub(super) holder: OsString,
}

impl TryFrom<&DisplacedEntry> for () {
    type Error = io::Error;

    fn try_from(entry: &DisplacedEntry) -> io::Result<Self> {
        ExclusiveRenameAt::try_from((
            &*entry.slot.directory.file,
            entry.holder.as_os_str(),
            &*entry.parent.file,
            entry.name.as_os_str(),
        ))
        .map(|_| ())
    }
}

impl
    TryFrom<(
        &PathReceipt,
        &LinkPaths,
        NativeDirectory,
        OsString,
        File,
        &vmux_job::CancelToken,
    )> for PathChanged
{
    type Error = String;

    fn try_from(
        (receipt, pair, parent, name, original, cancel): (
            &PathReceipt,
            &LinkPaths,
            NativeDirectory,
            OsString,
            File,
            &vmux_job::CancelToken,
        ),
    ) -> Result<Self, Self::Error> {
        let slot = OwnedDirectory::try_from((receipt, parent.clone()))
            .map_err(|error| error.to_string())?;
        let holder = OsString::from("entry");
        match ExclusiveRenameAt::try_from((
            &*parent.file,
            name.as_os_str(),
            &*slot.directory.file,
            holder.as_os_str(),
        )) {
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self(false)),
            Err(error) => return Err(error.to_string()),
        }
        let entry = DisplacedEntry {
            parent: parent.clone(),
            name,
            slot,
            holder,
        };
        let owned = (|| -> Result<bool, String> {
            let moved =
                OpenedEntry::try_from((&*entry.slot.directory.file, entry.holder.as_os_str()))
                    .map_err(|error| error.to_string())?
                    .0;
            let same = SameFile::try_from((&original, &moved))
                .map_err(|error| error.to_string())?
                .0;
            Ok(same
                && bool::try_from(LinkMatch {
                    directory: &entry.slot.directory,
                    name: &entry.holder,
                    original_parent: &parent,
                    source: &pair.source,
                })?)
        })();
        if matches!(owned, Ok(true)) && !bool::from(cancel) {
            match UnlinkedAt::try_from((
                &*entry.slot.directory.file,
                entry.holder.as_os_str(),
                false,
            )) {
                Ok(_) => return Ok(Self::from(receipt)),
                Err(error) => {
                    receipt.0.displaced_len.fetch_add(1, Ordering::AcqRel);
                    let _ = receipt.0.displaced_tx.send(entry);
                    return Err(error.to_string());
                }
            }
        }
        if let Err(error) = <()>::try_from(&entry) {
            let retained = DirectoryLocation::try_from(&*entry.slot.directory.file)
                .map(|location| location.0)
                .unwrap_or_else(|_| pair.target.clone());
            receipt.0.displaced_len.fetch_add(1, Ordering::AcqRel);
            let _ = receipt.0.displaced_tx.send(entry);
            return Err(format!(
                "link replacement retained at {}: {error}",
                retained.display()
            ));
        }
        owned?;
        if bool::from(cancel) {
            return Err("link removal canceled".into());
        }
        Ok(Self(false))
    }
}

impl TryFrom<(&NativeDirectory, &OsStr, bool)> for NativeDirectory {
    type Error = io::Error;

    fn try_from((parent, name, scoped): (&NativeDirectory, &OsStr, bool)) -> io::Result<Self> {
        Ok(Self {
            file: Arc::new(OpenedChildDirectory::try_from((&*parent.file, name, scoped))?.0),
        })
    }
}

impl TryFrom<(&PathReceipt, NativeDirectory)> for OwnedDirectory {
    type Error = io::Error;

    fn try_from((receipt, parent): (&PathReceipt, NativeDirectory)) -> io::Result<Self> {
        for _ in 0..8 {
            let name = OsString::from(format!(".vmux-link-{}", uuid::Uuid::new_v4().simple()));
            match PrivateSubdirCreated::try_from((&*parent.file, name.as_os_str())) {
                Ok(_) => {}
                Err(error) if error.kind() == ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(error),
            }
            let directory = match NativeDirectory::try_from((&parent, name.as_os_str(), true)) {
                Ok(directory) => directory,
                Err(error) => {
                    receipt.0.unverified_len.fetch_add(1, Ordering::AcqRel);
                    let _ = receipt
                        .0
                        .unverified_tx
                        .send(UnverifiedDirectory { parent, name });
                    return Err(error);
                }
            };
            return Ok(Self {
                parent,
                name,
                directory,
                private: true,
                cleanup: Arc::downgrade(&receipt.0),
            });
        }
        Err(io::Error::other(
            "native link staging collisions exceeded limit",
        ))
    }
}

#[derive(Clone, Copy)]
pub(super) struct OwnedDirectoryRemoved;

impl TryFrom<(&PathReceipt, &OwnedDirectory)> for OwnedDirectoryRemoved {
    type Error = io::Error;

    fn try_from((handle, directory): (&PathReceipt, &OwnedDirectory)) -> io::Result<Self> {
        let current =
            match OpenedEntry::try_from((&*directory.parent.file, directory.name.as_os_str())) {
                Ok(current) => current.0,
                Err(error) if error.kind() == ErrorKind::NotFound => return Ok(Self),
                Err(error) => return Err(error),
            };
        if !SameFile::try_from((&current, &*directory.directory.file))?.0 {
            return Ok(Self);
        }
        let slot = OwnedDirectory::try_from((handle, directory.parent.clone()))?;
        let holder = OsString::from("entry");
        ExclusiveRenameAt::try_from((
            &*directory.parent.file,
            directory.name.as_os_str(),
            &*slot.directory.file,
            holder.as_os_str(),
        ))?;
        let entry = DisplacedEntry {
            parent: directory.parent.clone(),
            name: directory.name.clone(),
            slot,
            holder,
        };
        let moved =
            match OpenedEntry::try_from((&*entry.slot.directory.file, entry.holder.as_os_str())) {
                Ok(moved) => moved.0,
                Err(error) => {
                    handle.0.displaced_len.fetch_add(1, Ordering::AcqRel);
                    let _ = handle.0.displaced_tx.send(entry);
                    return Err(error);
                }
            };
        let same = SameFile::try_from((&moved, &*directory.directory.file)).map(|same| same.0);
        if matches!(same, Ok(true)) {
            match UnlinkedAt::try_from((
                &*entry.slot.directory.file,
                entry.holder.as_os_str(),
                true,
            )) {
                Ok(_) => return Ok(Self),
                Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => {}
                Err(error) => {
                    if <()>::try_from(&entry).is_err() {
                        handle.0.displaced_len.fetch_add(1, Ordering::AcqRel);
                        let _ = handle.0.displaced_tx.send(entry);
                    }
                    return Err(error);
                }
            }
        }
        if let Err(error) = <()>::try_from(&entry) {
            handle.0.displaced_len.fetch_add(1, Ordering::AcqRel);
            let _ = handle.0.displaced_tx.send(entry);
            return Err(error);
        }
        same.map(|_| Self)
    }
}

#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
impl NativeDirectory {
    pub(super) fn open(path: &Path) -> io::Result<Self> {
        Ok(Self {
            file: Arc::new(OpenedDirectory::try_from(path)?.0),
        })
    }
}
