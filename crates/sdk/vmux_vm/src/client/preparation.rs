use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use crate::platform::{CancellableProcessExit, FileDevIno};
use crate::storage::fs::RegularFile;

#[derive(Clone)]
pub struct Owner {
    pub(super) scope: PathBuf,
    pub cancelled: Arc<AtomicBool>,
    lifetime: Option<Arc<AtomicBool>>,
}

impl From<PathBuf> for Owner {
    fn from(scope: PathBuf) -> Self {
        let mut normalized = None;
        for ancestor in scope.ancestors() {
            if let Ok(resolved) = ancestor.canonicalize()
                && let Ok(suffix) = scope.strip_prefix(ancestor)
            {
                normalized = Some(resolved.join(suffix));
                break;
            }
        }
        Self {
            scope: normalized.unwrap_or(scope),
            cancelled: Arc::new(AtomicBool::new(false)),
            lifetime: None,
        }
    }
}

impl From<&Owner> for Owner {
    fn from(parent: &Owner) -> Self {
        Self {
            scope: parent.scope.clone(),
            cancelled: Arc::new(AtomicBool::new(false)),
            lifetime: Some(
                parent
                    .lifetime
                    .as_ref()
                    .unwrap_or(&parent.cancelled)
                    .clone(),
            ),
        }
    }
}

impl TryFrom<&Owner> for () {
    type Error = io::Error;

    fn try_from(owner: &Owner) -> io::Result<Self> {
        if owner.cancelled.load(Ordering::Acquire)
            || owner
                .lifetime
                .as_ref()
                .is_some_and(|token| token.load(Ordering::Acquire))
        {
            return Err(io::Error::new(
                io::ErrorKind::Interrupted,
                "application VM startup cancelled",
            ));
        }
        Ok(())
    }
}

pub(crate) struct Preparation<'a> {
    owner: Option<&'a Owner>,
    stop: Option<(PathBuf, Option<File>)>,
}

impl<'a> From<Option<&'a Owner>> for Preparation<'a> {
    fn from(owner: Option<&'a Owner>) -> Self {
        Self { owner, stop: None }
    }
}

impl<'a> TryFrom<(Preparation<'a>, &Path)> for Preparation<'a> {
    type Error = io::Error;

    fn try_from((mut preparation, directory): (Preparation<'a>, &Path)) -> io::Result<Self> {
        let path = directory.join("stop.request");
        let previous = Option::<File>::try_from(&RegularFile::from(&path))?;
        preparation.stop = Some((path, previous));
        Ok(preparation)
    }
}

impl TryFrom<&Preparation<'_>> for () {
    type Error = io::Error;

    fn try_from(preparation: &Preparation<'_>) -> io::Result<Self> {
        if let Some(owner) = preparation.owner {
            <()>::try_from(owner)?;
        }
        if let Some((path, previous)) = &preparation.stop {
            let current = Option::<(u64, u64)>::try_from(&RegularFile::from(path))?;
            let previous = previous
                .as_ref()
                .map(|file| FileDevIno::try_from(file).map(|dev_ino| dev_ino.0))
                .transpose()?;
            if current != previous {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "VM startup cancelled by Stop",
                ));
            }
        }
        Ok(())
    }
}

impl TryFrom<(&Preparation<'_>, &mut Command)> for CancellableProcessExit {
    type Error = io::Error;

    fn try_from((preparation, command): (&Preparation<'_>, &mut Command)) -> io::Result<Self> {
        Self::try_from((command, || <()>::try_from(preparation)))
    }
}
