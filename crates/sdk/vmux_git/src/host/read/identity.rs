use std::path::Path;
#[cfg(feature = "ui")]
use std::path::PathBuf;
#[cfg(feature = "ui")]
use std::time::Instant;

#[cfg(feature = "ui")]
use bevy_ecs::prelude::*;
use bevy_reflect::Reflect;
use vmux_path::PathIdentity;

use crate::platform::{MetadataIdentity, MetadataMarker};

#[derive(Clone, Debug, PartialEq, Eq, Reflect)]
#[reflect(opaque)]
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
        let metadata = path.metadata().ok()?;
        Some(MetadataIdentity::from(&metadata).0)
    }

    fn marker(path: &Path) -> Option<(u64, u64, u64, i64, i64)> {
        let metadata = path.metadata().ok()?;
        Some(MetadataMarker::from(&metadata).0)
    }

    pub fn matches(&self, path: &Path) -> bool {
        *self == Self::capture(path)
    }

    pub fn path(&self) -> &Path {
        self.path.as_path()
    }

    #[cfg(feature = "ui")]
    pub(in crate::host) fn valid(&self) -> bool {
        self.matches(self.path.as_path())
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
        let requested = PathBuf::from(PathIdentity::lexical(path));
        if requested != source.requested && requested != source.root.path.as_path() {
            return Self(false);
        }
        Self(
            source.root.valid()
                && (source.request.matches(Path::new(path))
                    || source.root.matches(Path::new(path))),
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
impl RepositoryRequestIdentity {
    pub(in crate::host) fn capture(path: &Path) -> Self {
        Self {
            source: SourceIdentity::capture(path),
            accepted: Instant::now(),
        }
    }
}
