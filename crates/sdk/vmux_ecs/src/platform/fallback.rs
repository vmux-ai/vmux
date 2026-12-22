use std::fs::{File, OpenOptions};
use std::io;
use std::path::Path;

use super::EcsPlatform;

pub(crate) struct Host;

impl EcsPlatform for Host {
    fn open_regular_nonblock(path: &Path) -> io::Result<File> {
        if !std::fs::metadata(path)?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "content digest requires a regular file",
            ));
        }
        let file = OpenOptions::new().read(true).open(path)?;
        if !file.metadata()?.file_type().is_file() {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "content digest requires a regular file",
            ));
        }
        Ok(file)
    }

    #[cfg(all(host, feature = "host"))]
    fn apply_nofollow_nonblock_flags(_options: &mut OpenOptions) {}
}
