use std::fs::{self, OpenOptions};
use std::io::{self, Error, ErrorKind};
use std::path::Path;

#[cfg(all(host, feature = "host"))]
use super::NofollowNonblockFlags;
use super::OpenedRegularFile;

impl TryFrom<&Path> for OpenedRegularFile {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        if !fs::metadata(path)?.file_type().is_file() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "content digest requires a regular file",
            ));
        }
        let file = OpenOptions::new().read(true).open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(Error::new(
                ErrorKind::InvalidInput,
                "content digest requires a regular file",
            ));
        }
        Ok(Self(file))
    }
}

#[cfg(all(host, feature = "host"))]
impl From<&mut OpenOptions> for NofollowNonblockFlags {
    fn from(_options: &mut OpenOptions) -> Self {
        Self(())
    }
}
