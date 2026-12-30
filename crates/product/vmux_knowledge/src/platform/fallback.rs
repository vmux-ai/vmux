#[cfg(feature = "host")]
use std::io;
#[cfg(feature = "host")]
use std::path::Path;

#[cfg(feature = "host")]
use super::CreatedSymlink;

#[cfg(feature = "host")]
pub(crate) const SUPPORTS_SYMLINKS: bool = false;

#[cfg(feature = "host")]
impl TryFrom<(&Path, &Path)> for CreatedSymlink {
    type Error = io::Error;

    fn try_from((_original, _link): (&Path, &Path)) -> io::Result<Self> {
        Ok(Self(()))
    }
}
