use std::io;
use std::path::Path;

use super::SyncedDir;

impl TryFrom<&Path> for SyncedDir {
    type Error = io::Error;

    fn try_from(_dir: &Path) -> io::Result<Self> {
        Ok(Self(()))
    }
}
