use std::fs::Metadata;
use std::path::Path;

pub(crate) struct SameEntry(pub(crate) bool);

impl From<(&Path, &Path, &Metadata, &Metadata)> for SameEntry {
    fn from(
        (source, target, source_meta, target_meta): (&Path, &Path, &Metadata, &Metadata),
    ) -> Self {
        let _ = (source_meta, target_meta);
        Self(source.canonicalize().ok() == target.canonicalize().ok())
    }
}
