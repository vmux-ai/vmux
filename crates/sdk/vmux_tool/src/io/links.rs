use std::io::{self, ErrorKind};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use bevy_ecs::prelude::Component as EcsComponent;
use directory::{
    DisplacedEntry, NativeDirectory, OwnedDirectory, PrivateCleanup, UnverifiedDirectory,
};
use paths::{LinkMatch, LinkPaths, RelativeLink};
use vmux_job::{CancelToken, Job};

mod directory;
mod paths;
#[cfg(all(test, any(target_os = "macos", target_os = "linux")))]
mod tests;

#[derive(Clone, Default)]
pub struct PathReceipt(Arc<Mutex<Receipt>>);

#[derive(Default)]
struct Receipt {
    changed: bool,
    directories: Vec<OwnedDirectory>,
    displaced: Vec<DisplacedEntry>,
    unverified: Vec<UnverifiedDirectory>,
    private: Arc<Mutex<Vec<PrivateCleanup>>>,
}

impl Receipt {
    fn cleanup_private(&self) -> Result<(), String> {
        let mut pending = {
            let mut queue = self.private.lock().map_err(|error| error.to_string())?;
            std::mem::take(&mut *queue)
        };
        while let Some(directory) = pending.pop() {
            if let Err(error) = directory.cleanup() {
                pending.push(directory);
                self.private
                    .lock()
                    .map_err(|error| error.to_string())?
                    .extend(pending);
                return Err(error.to_string());
            }
        }
        Ok(())
    }
    fn cleanup_directory(&mut self, directory: &OwnedDirectory) -> io::Result<()> {
        let current = match directory.parent.entry(&directory.name) {
            Ok(current) => current,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(()),
            Err(error) => return Err(error),
        };
        if !NativeDirectory::same(&current, &directory.directory.file)? {
            return Ok(());
        }
        let slot = NativeDirectory::private(
            directory.parent.clone(),
            &mut self.unverified,
            &self.private,
        )?;
        let holder = std::ffi::OsString::from("entry");
        directory
            .parent
            .move_exclusive(&directory.name, &slot.directory, &holder)?;
        let entry = DisplacedEntry {
            parent: directory.parent.clone(),
            name: directory.name.clone(),
            slot,
            holder,
        };
        let moved = match entry.slot.directory.entry(&entry.holder) {
            Ok(moved) => moved,
            Err(error) => {
                self.displaced.push(entry);
                return Err(error);
            }
        };
        let same = NativeDirectory::same(&moved, &directory.directory.file);
        if matches!(same, Ok(true)) {
            match entry.slot.directory.remove(&entry.holder, true) {
                Ok(()) => return Ok(()),
                Err(error) if error.kind() == ErrorKind::DirectoryNotEmpty => {}
                Err(error) => {
                    if entry.restore().is_err() {
                        self.displaced.push(entry);
                    }
                    return Err(error);
                }
            }
        }
        if let Err(error) = entry.restore() {
            self.displaced.push(entry);
            return Err(error);
        }
        same.map(|_| ())
    }
}

#[derive(Clone, Copy)]
pub struct PathReceiptOps<'a>(pub &'a PathReceipt);

impl PathReceiptOps<'_> {
    pub fn changed(self) -> bool {
        self.0.0.lock().unwrap().changed
    }

    pub fn pending(self) -> bool {
        let receipt = self.0.0.lock().unwrap();
        !receipt.directories.is_empty()
            || !receipt.displaced.is_empty()
            || !receipt.unverified.is_empty()
            || !receipt.private.lock().unwrap().is_empty()
    }

    pub fn commit(self) {
        self.0.0.lock().unwrap().directories.clear();
    }

    pub(super) fn record(self) {
        self.0.0.lock().unwrap().changed = true;
    }

    fn directory(self, directory: OwnedDirectory) {
        self.0.0.lock().unwrap().directories.push(directory);
    }

    fn displaced(self, entry: DisplacedEntry) {
        self.0.0.lock().unwrap().displaced.push(entry);
    }

    fn private(self, parent: Arc<NativeDirectory>) -> io::Result<OwnedDirectory> {
        let mut receipt = self
            .0
            .0
            .lock()
            .map_err(|error| io::Error::other(error.to_string()))?;
        let Receipt {
            unverified,
            private,
            ..
        } = &mut *receipt;
        NativeDirectory::private(parent, unverified, private)
    }

    fn reconcile(self) -> Result<(), String> {
        let mut receipt = self.0.0.lock().map_err(|error| error.to_string())?;
        while let Some(directory) = receipt.unverified.pop() {
            if let Err(error) = directory.released() {
                receipt.unverified.push(directory);
                return Err(error.to_string());
            }
        }
        while let Some(entry) = receipt.displaced.pop() {
            if let Err(error) = entry.restore() {
                receipt.displaced.push(entry);
                return Err(error.to_string());
            }
        }
        receipt.cleanup_private()?;
        while let Some(directory) = receipt.directories.pop() {
            if let Err(error) = receipt.cleanup_directory(&directory) {
                receipt.directories.push(directory);
                return Err(error.to_string());
            }
            if let Err(error) = receipt.cleanup_private() {
                receipt.directories.push(directory);
                return Err(error);
            }
        }
        receipt.cleanup_private()
    }
}

#[derive(EcsComponent)]
pub struct PathChanged(pub bool);

#[derive(Clone)]
pub struct CleanupPath {
    pub receipt: PathReceipt,
}

impl Job for CleanupPath {
    type Output = Result<PathChanged, String>;

    fn run(self) -> Self::Output {
        PathReceiptOps(&self.receipt)
            .reconcile()
            .map(|()| PathChanged(false))
    }
}

#[derive(Clone)]
pub struct LinkPath {
    pub source: PathBuf,
    pub source_may_be_missing: bool,
    pub target: PathBuf,
    pub boundary: Option<PathBuf>,
    pub receipt: PathReceipt,
}

impl Job for LinkPath {
    type Output = Result<PathChanged, String>;

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err("link creation canceled".into());
        }
        let source = if self.boundary.is_some() && !self.source_may_be_missing {
            self.source
                .canonicalize()
                .map_err(|error| error.to_string())?
        } else {
            self.source
        };
        let pair = LinkPaths::new(source, self.target, self.boundary)?;
        let parent = pair
            .parent(true, &self.receipt, cancel)
            .map_err(|error| error.to_string())?;
        let name = pair.name()?;
        match parent.entry(&name) {
            Ok(entry) => {
                if entry
                    .metadata()
                    .map_err(|error| error.to_string())?
                    .file_type()
                    .is_symlink()
                    && bool::try_from(LinkMatch {
                        directory: &parent,
                        name: &name,
                        original_parent: &parent,
                        source: &pair.source,
                    })?
                {
                    return Ok(PathChanged(false));
                }
                return Err(format!(
                    "link target is occupied: {}",
                    pair.target.display()
                ));
            }
            Err(error) if error.kind() == ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        if cancel.is_canceled() {
            return Err("link creation canceled".into());
        }
        let location = parent.location().map_err(|error| error.to_string())?;
        let relative = PathBuf::from(RelativeLink {
            from: &location,
            to: &pair.source,
        });
        match parent.link(&relative, &name) {
            Ok(()) => {
                PathReceiptOps(&self.receipt).record();
                Ok(PathChanged(true))
            }
            Err(error)
                if error.kind() == ErrorKind::AlreadyExists
                    && bool::try_from(LinkMatch {
                        directory: &parent,
                        name: &name,
                        original_parent: &parent,
                        source: &pair.source,
                    })? =>
            {
                Ok(PathChanged(false))
            }
            Err(error) => Err(error.to_string()),
        }
    }
}

#[derive(Clone)]
pub struct UnlinkPath {
    pub source: PathBuf,
    pub target: PathBuf,
    pub boundary: Option<PathBuf>,
    pub receipt: PathReceipt,
}

impl Job for UnlinkPath {
    type Output = Result<PathChanged, String>;

    fn run_with_cancel(self, cancel: &CancelToken) -> Self::Output {
        if cancel.is_canceled() {
            return Err("link removal canceled".into());
        }
        let pair = LinkPaths::new(
            self.source.clone(),
            self.target.clone(),
            self.boundary.clone(),
        )?;
        let parent = match pair.parent(false, &self.receipt, cancel) {
            Ok(parent) => parent,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(PathChanged(false)),
            Err(error) => return Err(error.to_string()),
        };
        let name = pair.name()?;
        let original = match parent.entry(&name) {
            Ok(entry) => entry,
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(PathChanged(false)),
            Err(error) => return Err(error.to_string()),
        };
        if !original
            .metadata()
            .map_err(|error| error.to_string())?
            .file_type()
            .is_symlink()
            || !bool::try_from(LinkMatch {
                directory: &parent,
                name: &name,
                original_parent: &parent,
                source: &pair.source,
            })?
        {
            return Ok(PathChanged(false));
        }
        self.remove(pair, parent, name, original, cancel)
    }
}

impl UnlinkPath {
    fn remove(
        self,
        pair: LinkPaths,
        parent: Arc<NativeDirectory>,
        name: std::ffi::OsString,
        original: std::fs::File,
        cancel: &CancelToken,
    ) -> Result<PathChanged, String> {
        let slot = PathReceiptOps(&self.receipt)
            .private(parent.clone())
            .map_err(|error| error.to_string())?;
        let holder = std::ffi::OsString::from("entry");
        match parent.move_exclusive(&name, &slot.directory, &holder) {
            Ok(()) => {}
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(PathChanged(false)),
            Err(error) => return Err(error.to_string()),
        }
        let entry = DisplacedEntry {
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
                    PathReceiptOps(&self.receipt).record();
                    return Ok(PathChanged(true));
                }
                Err(error) => {
                    PathReceiptOps(&self.receipt).displaced(entry);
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
            PathReceiptOps(&self.receipt).displaced(entry);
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
