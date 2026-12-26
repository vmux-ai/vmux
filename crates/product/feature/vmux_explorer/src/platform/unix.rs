use std::fs::Metadata;
use std::os::unix::fs::MetadataExt;
use std::path::Path;

pub(crate) struct SameEntry(pub(crate) bool);

impl From<(&Path, &Path, &Metadata, &Metadata)> for SameEntry {
    fn from(
        (source, target, source_meta, target_meta): (&Path, &Path, &Metadata, &Metadata),
    ) -> Self {
        let _ = (source, target);
        Self(source_meta.dev() == target_meta.dev() && source_meta.ino() == target_meta.ino())
    }
}
