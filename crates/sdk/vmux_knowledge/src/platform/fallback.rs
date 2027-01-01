use std::io;
use std::path::Path;

use super::CreatedSymlink;

pub(crate) const SUPPORTS_SYMLINKS: bool = false;

impl TryFrom<(&Path, &Path)> for CreatedSymlink {
    type Error = io::Error;

    fn try_from((_original, _link): (&Path, &Path)) -> io::Result<Self> {
        Ok(Self(()))
    }
}
