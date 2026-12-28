use std::fs::{self, File, Metadata, OpenOptions};
#[cfg(not(feature = "installer-jobs"))]
use std::io;
#[cfg(feature = "installer-jobs")]
use std::io::{self, Read};
use std::path::Path;

use super::{
    ArchiveModeSet, ArchiveSymlinkCreated, BinLinkStaged, RegularNonReparse,
    RegularReadFlagsApplied, SameFileVerified, StagedBinReplaced,
};
#[cfg(feature = "installer-jobs")]
use super::{CopiedBinMatched, ExecutableMarked};

impl From<&mut OpenOptions> for RegularReadFlagsApplied {
    fn from(_options: &mut OpenOptions) -> Self {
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

    fn try_from((_target, _link): (&Path, &Path)) -> Result<Self, Self::Error> {
        Err("symbolic links are unsupported on this platform".to_string())
    }
}

impl TryFrom<(&Path, u32)> for ArchiveModeSet {
    type Error = String;

    fn try_from((_path, _mode): (&Path, u32)) -> Result<Self, Self::Error> {
        Ok(Self(()))
    }
}

impl TryFrom<(&File, &File)> for SameFileVerified {
    type Error = String;

    fn try_from((_first, _second): (&File, &File)) -> Result<Self, Self::Error> {
        Ok(Self(()))
    }
}

#[cfg(feature = "installer-jobs")]
impl TryFrom<(&Path, &Metadata)> for ExecutableMarked {
    type Error = String;

    fn try_from((_path, _metadata): (&Path, &Metadata)) -> Result<Self, Self::Error> {
        Ok(Self(()))
    }
}

impl TryFrom<(&Path, &Path)> for BinLinkStaged {
    type Error = io::Error;

    fn try_from((target, temporary): (&Path, &Path)) -> io::Result<Self> {
        fs::copy(target, temporary)?;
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
    fn from((path, expected, metadata): (&Path, &Path, &Metadata)) -> Self {
        if !RegularNonReparse::from(metadata).0 {
            return Self(false);
        }
        let Ok(exp) = fs::metadata(expected) else {
            return Self(false);
        };
        if !exp.is_file() || exp.len() != metadata.len() {
            return Self(false);
        }
        let Ok(mut a) = OpenOptions::new().read(true).open(path) else {
            return Self(false);
        };
        let Ok(mut b) = OpenOptions::new().read(true).open(expected) else {
            return Self(false);
        };
        let (mut buf_a, mut buf_b) = ([0u8; 8192], [0u8; 8192]);
        loop {
            let Ok(n) = a.read(&mut buf_a) else {
                return Self(false);
            };
            let Ok(m) = b.read(&mut buf_b) else {
                return Self(false);
            };
            if n != m || buf_a[..n] != buf_b[..m] {
                return Self(false);
            }
            if n == 0 {
                return Self(true);
            }
        }
    }
}
