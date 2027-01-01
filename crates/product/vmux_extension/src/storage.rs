use std::fs;
#[cfg(feature = "host")]
use std::io;
use std::path::Path;

#[cfg(feature = "host")]
use vmux_path::AtomicPublication;
use vmux_path::{DirectoryEntries, DirectoryTreeCreated};

pub(crate) struct DirectoryTreeCopy<'a> {
    pub(crate) source: &'a Path,
    pub(crate) destination: &'a Path,
    pub(crate) kind: &'a str,
}

impl TryFrom<DirectoryTreeCopy<'_>> for () {
    type Error = String;

    fn try_from(copy: DirectoryTreeCopy<'_>) -> Result<Self, Self::Error> {
        let mut stack = vec![(copy.source.to_path_buf(), copy.destination.to_path_buf())];
        while let Some((source, destination)) = stack.pop() {
            DirectoryTreeCreated::try_from(destination.as_path())
                .map_err(|error| error.to_string())?;
            for entry in DirectoryEntries::try_from(source.as_path())
                .map_err(|error| error.to_string())?
                .0
            {
                let entry = entry.map_err(|error| error.to_string())?;
                let file_type = entry.file_type().map_err(|error| error.to_string())?;
                let target = destination.join(entry.file_name());
                if file_type.is_dir() {
                    stack.push((entry.path(), target));
                } else if file_type.is_file() {
                    fs::copy(entry.path(), target).map_err(|error| error.to_string())?;
                } else {
                    return Err(format!(
                        "unsupported {} entry: {}",
                        copy.kind,
                        entry.path().display()
                    ));
                }
            }
        }
        Ok(())
    }
}

#[cfg(feature = "host")]
pub(crate) struct RegularAtomicWrite<'a> {
    pub(crate) path: &'a Path,
    pub(crate) contents: &'a [u8],
}

#[cfg(feature = "host")]
impl TryFrom<RegularAtomicWrite<'_>> for () {
    type Error = String;

    fn try_from(write: RegularAtomicWrite<'_>) -> Result<Self, Self::Error> {
        match fs::symlink_metadata(write.path) {
            Ok(meta) if meta.file_type().is_symlink() || !meta.file_type().is_file() => {
                return Err("extension path must be a regular file".into());
            }
            Ok(_) => {}
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.to_string()),
        }
        AtomicPublication::from((write.path, write.contents))
            .result
            .map_err(|error| error.to_string())
    }
}
