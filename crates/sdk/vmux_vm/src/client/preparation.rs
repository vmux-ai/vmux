use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitStatus};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use crate::platform::{CancellableProcessExit, FileDevIno};
use crate::storage::fs::RegularFile;

#[derive(Clone)]
pub struct Owner {
    pub(super) scope: PathBuf,
    cancelled: Arc<AtomicBool>,
    lifetime: Option<Arc<AtomicBool>>,
}

impl Owner {
    pub fn new(scope: PathBuf) -> Self {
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

    pub fn operation(&self) -> Self {
        Self {
            scope: self.scope.clone(),
            cancelled: Arc::new(AtomicBool::new(false)),
            lifetime: Some(self.lifetime.as_ref().unwrap_or(&self.cancelled).clone()),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
    }

    pub(crate) fn check(&self) -> io::Result<()> {
        if self.cancelled.load(Ordering::Acquire)
            || self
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

impl<'a> Preparation<'a> {
    pub(crate) fn new(owner: Option<&'a Owner>) -> Self {
        Self { owner, stop: None }
    }

    pub(super) fn watch(mut self, directory: &Path) -> io::Result<Self> {
        let path = directory.join("stop.request");
        let previous = RegularFile::new(&path).open_optional()?;
        self.stop = Some((path, previous));
        Ok(self)
    }

    pub(crate) fn check(&self) -> io::Result<()> {
        if let Some(owner) = self.owner {
            owner.check()?;
        }
        if let Some((path, previous)) = &self.stop {
            let current = RegularFile::new(path).dev_ino()?;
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

    pub(crate) fn run(&self, command: &mut Command) -> io::Result<ExitStatus> {
        CancellableProcessExit::try_from((command, || self.check())).map(|exit| exit.0)
    }
}
