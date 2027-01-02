use std::fs::{self, File, Metadata, OpenOptions};
use std::io;
use std::os::unix::fs::{self as unix_fs, MetadataExt, OpenOptionsExt};
use std::path::Path;

use vmux_path::FileModeSet;

use super::{
    ArchiveModeSet, ArchiveSymlinkCreated, BinLinkStaged, RegularNonReparse,
    RegularReadFlagsApplied, SameFileVerified, StagedBinReplaced,
};
#[cfg(feature = "installer-jobs")]
use super::{CopiedBinMatched, ExecutableMarked};

impl From<&mut OpenOptions> for RegularReadFlagsApplied {
    fn from(options: &mut OpenOptions) -> Self {
        options.custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK);
        Self(())
    }
}

impl From<&Metadata> for RegularNonReparse {
    fn from(metadata: &Metadata) -> Self {
        let kind = metadata.file_type();
        Self(kind.is_file() && !kind.is_symlink())
    }
}

impl TryFrom<(&Path, &Path)> for ArchiveSymlinkCreated {
    type Error = String;

    fn try_from((target, link): (&Path, &Path)) -> Result<Self, Self::Error> {
        unix_fs::symlink(target, link).map_err(|error| error.to_string())?;
        Ok(Self(()))
    }
}

impl TryFrom<(&Path, u32)> for ArchiveModeSet {
    type Error = String;

    fn try_from((path, mode): (&Path, u32)) -> Result<Self, Self::Error> {
        FileModeSet::try_from((path, mode & 0o777))
            .map(|_| ())
            .map_err(|error| error.to_string())?;
        Ok(Self(()))
    }
}

impl TryFrom<(&File, &File)> for SameFileVerified {
    type Error = String;

    fn try_from((first, second): (&File, &File)) -> Result<Self, Self::Error> {
        let first = first.metadata().map_err(|error| error.to_string())?;
        let second = second.metadata().map_err(|error| error.to_string())?;
        if first.dev() != second.dev() || first.ino() != second.ino() {
            return Err("archive file changed during extraction".to_string());
        }
        Ok(Self(()))
    }
}

#[cfg(feature = "installer-jobs")]
impl TryFrom<(&Path, &Metadata)> for ExecutableMarked {
    type Error = String;

    fn try_from((path, _metadata): (&Path, &Metadata)) -> Result<Self, Self::Error> {
        FileModeSet::try_from((path, 0o755))
            .map(|_| ())
            .map_err(|error| error.to_string())?;
        Ok(Self(()))
    }
}

impl TryFrom<(&Path, &Path)> for BinLinkStaged {
    type Error = io::Error;

    fn try_from((target, temporary): (&Path, &Path)) -> io::Result<Self> {
        unix_fs::symlink(target, temporary)?;
        Ok(Self(()))
    }
}

impl TryFrom<(&Path, &Path)> for StagedBinReplaced {
    type Error = io::Error;

    fn try_from((temporary, link): (&Path, &Path)) -> io::Result<Self> {
        fs::rename(temporary, link)?;
        Ok(Self(()))
    }
}

#[cfg(feature = "installer-jobs")]
impl From<(&Path, &Path, &Metadata)> for CopiedBinMatched {
    fn from((_path, _expected, _metadata): (&Path, &Path, &Metadata)) -> Self {
        Self(false)
    }
}
