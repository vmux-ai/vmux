#[cfg(feature = "host")]
use std::fs;
#[cfg(feature = "host")]
use std::io;
#[cfg(feature = "host")]
use std::path::Path;

#[cfg(feature = "host")]
use vmux_path::AtomicFile;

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
        AtomicFile::write(write.path, write.contents).map_err(|error| error.to_string())
    }
}
