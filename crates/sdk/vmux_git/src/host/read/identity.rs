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

pub(in crate::host) struct PageRepositorySourceOps<'a>(
    pub(in crate::host) &'a PageRepositorySource,
);

impl PageRepositorySourceOps<'_> {
    pub(in crate::host) fn matches(&self, path: &str) -> bool {
        let requested = PathIdentity::lexical(path).into_path_buf();
        if requested != self.0.requested && requested != self.0.root.path.as_path() {
            return false;
        }
        self.0.root.valid()
            && (self.0.request.matches(Path::new(path)) || self.0.root.matches(Path::new(path)))
    }

    pub(in crate::host) fn request_alias(&self) -> (PathBuf, SourceIdentity) {
        (self.0.requested.clone(), self.0.request.clone())
    }

    pub(in crate::host) fn source_at(&self, path: &str) -> SourceIdentity {
        if PathIdentity::lexical(path).into_path_buf() == self.0.requested {
            return self.0.request.clone();
        }
        self.0.root.clone()
    }
}

pub(in crate::host) struct PageRepositorySourceMut<'a>(
    pub(in crate::host) &'a mut PageRepositorySource,
);

impl PageRepositorySourceMut<'_> {
    pub(in crate::host) fn preserve_request(&mut self, previous: &PageRepositorySource) {
        if self.0.root == previous.root {
            self.0.requested.clone_from(&previous.requested);
            self.0.request.clone_from(&previous.request);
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
