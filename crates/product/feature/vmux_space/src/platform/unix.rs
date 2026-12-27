use std::fs::OpenOptions;
use std::io;
use std::path::Path;

use super::SyncedDir;

impl TryFrom<&Path> for SyncedDir {
    type Error = io::Error;

    fn try_from(dir: &Path) -> io::Result<Self> {
        OpenOptions::new().read(true).open(dir)?.sync_all()?;
        Ok(Self(()))
    }
}
