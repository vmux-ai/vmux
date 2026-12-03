use std::path::{Path, PathBuf};
use std::time::Instant;

use bevy_ecs::prelude::*;
use vmux_path::PathIdentity;

#[derive(Clone, PartialEq, Eq)]
pub struct SourceIdentity {
    pub(super) path: PathIdentity,
    directory: Option<(u64, u64)>,
    marker: Option<(u64, u64, u64, i64, i64)>,
}

impl SourceIdentity {
    pub fn capture(path: &Path) -> Self {
        let path = PathIdentity::resolve(path);
        Self {
            directory: Self::metadata(path.as_path()),
            marker: Self::marker(&path.as_path().join(".git")),
            path,
        }
    }

    fn metadata(path: &Path) -> Option<(u64, u64)> {
        crate::driver::GitFsIo::source_metadata(path)
    }

    fn marker(path: &Path) -> Option<(u64, u64, u64, i64, i64)> {
        crate::driver::GitFsIo::source_marker(path)
    }

    pub fn matches(&self, path: &Path) -> bool {
        *self == Self::capture(path)
    }

    pub fn path(&self) -> &Path {
        self.path.as_path()
    }

    pub(super) fn valid(&self) -> bool {
        self.matches(self.path.as_path())
    }
}

#[derive(Component, Clone)]
pub(in crate::host) struct PageRepositorySource {
    pub(super) requested: PathBuf,
    pub(super) request: SourceIdentity,
    pub(super) root: SourceIdentity,
}

impl PageRepositorySource {
    pub(in crate::host) fn matches(&self, path: &str) -> bool {
        let requested = PathIdentity::lexical(path).into_path_buf();
        if requested != self.requested && requested != self.root.path.as_path() {
            return false;
        }
        self.root.valid()
            && (self.request.matches(Path::new(path)) || self.root.matches(Path::new(path)))
    }

    pub(in crate::host) fn request_alias(&self) -> (PathBuf, SourceIdentity) {
        (self.requested.clone(), self.request.clone())
    }

    pub(in crate::host) fn source_at(&self, path: &str) -> SourceIdentity {
        if PathIdentity::lexical(path).into_path_buf() == self.requested {
            return self.request.clone();
        }
        self.root.clone()
    }

    pub(in crate::host) fn preserve_request(&mut self, previous: &Self) {
        if self.root == previous.root {
            self.requested.clone_from(&previous.requested);
            self.request.clone_from(&previous.request);
        }
    }
}

#[derive(Component, Clone)]
pub(in crate::host) struct RepositoryRequestIdentity {
    pub(super) source: SourceIdentity,
    pub(super) accepted: Instant,
}

impl RepositoryRequestIdentity {
    pub(in crate::host) fn capture(path: &Path) -> Self {
        Self {
            source: SourceIdentity::capture(path),
            accepted: Instant::now(),
        }
    }
}
