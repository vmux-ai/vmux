use std::path::Path;
#[cfg(feature = "ui")]
use std::path::PathBuf;
#[cfg(feature = "ui")]
use std::time::Instant;

#[cfg(feature = "ui")]
use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
#[cfg(feature = "ui")]
use vmux_path::LexicalPath;
use vmux_path::PathIdentity;

use crate::platform::{MetadataIdentity, MetadataMarker};

#[derive(Clone, Debug, PartialEq, Eq, Reflect)]
#[reflect(opaque)]
pub struct SourceIdentity {
    pub(super) path: PathIdentity,
    directory: Option<(u64, u64)>,
    marker: Option<(u64, u64, u64, i64, i64)>,
}

impl From<&Path> for SourceIdentity {
    fn from(path: &Path) -> Self {
        let path = PathIdentity::from(path);
        let directory = path
            .as_path()
            .metadata()
            .ok()
            .map(|metadata| MetadataIdentity::from(&metadata).0);
        let marker = path
            .as_path()
            .join(".git")
            .metadata()
            .ok()
            .map(|metadata| MetadataMarker::from(&metadata).0);
        Self {
            directory,
            marker,
            path,
        }
    }
}

impl AsRef<Path> for SourceIdentity {
    fn as_ref(&self) -> &Path {
        self.path.as_path()
    }
}

impl PartialEq<Path> for SourceIdentity {
    fn eq(&self, other: &Path) -> bool {
        let path = PathIdentity::from(other);
        if self.path != path {
            return false;
        }
        let directory = path
            .as_path()
            .metadata()
            .ok()
            .map(|metadata| MetadataIdentity::from(&metadata).0);
        if self.directory != directory {
            return false;
        }
        let marker = path
            .as_path()
            .join(".git")
            .metadata()
            .ok()
            .map(|metadata| MetadataMarker::from(&metadata).0);
        self.marker == marker
    }
}

#[cfg(feature = "ui")]
#[derive(Component, Clone)]
pub(in crate::host) struct PageRepositorySource {
    pub(in crate::host) requested: PathBuf,
    pub(in crate::host) request: SourceIdentity,
    pub(in crate::host) root: SourceIdentity,
}

#[cfg(feature = "ui")]
pub(in crate::host) struct SourceMatch(pub(in crate::host) bool);

#[cfg(feature = "ui")]
impl From<(&PageRepositorySource, &str)> for SourceMatch {
    fn from((source, path): (&PageRepositorySource, &str)) -> Self {
        let requested = PathBuf::from(PathIdentity::from(LexicalPath(path.as_ref())));
        if requested != source.requested && requested != source.root.path.as_path() {
            return Self(false);
        }
        let target = Path::new(path);
        Self(
            source.root == *source.root.as_ref()
                && (source.request == *target || source.root == *target),
        )
    }
}

#[cfg(feature = "ui")]
#[derive(Component, Clone)]
pub(in crate::host) struct RepositoryRequestIdentity {
    pub(super) source: SourceIdentity,
    pub(super) accepted: Instant,
}

#[cfg(feature = "ui")]
impl From<&Path> for RepositoryRequestIdentity {
    fn from(path: &Path) -> Self {
        Self {
            source: SourceIdentity::from(path),
            accepted: Instant::now(),
        }
    }
}
