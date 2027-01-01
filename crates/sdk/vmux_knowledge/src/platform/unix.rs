use std::io;
use std::os::unix::fs::symlink;
use std::path::Path;

use super::CreatedSymlink;

pub(crate) const SUPPORTS_SYMLINKS: bool = true;

impl TryFrom<(&Path, &Path)> for CreatedSymlink {
    type Error = io::Error;

    fn try_from((original, link): (&Path, &Path)) -> io::Result<Self> {
        symlink(original, link)?;
        Ok(Self(()))
    }
}
