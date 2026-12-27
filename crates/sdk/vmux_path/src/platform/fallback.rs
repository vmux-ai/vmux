use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use super::{
    CreateModeApplied, DirAllCreatedWithMode, ExecutableCandidates, FallbackExecutableDirs,
    FilePermissionsModeSet, FileUrlPath, HomeDir, IsExecutable, ParentDirSynced,
    PermissionsModeSet, RegularOpenFlagsApplied,
};

impl TryFrom<(&Path, u32)> for PermissionsModeSet {
    type Error = io::Error;

    fn try_from((_path, _mode): (&Path, u32)) -> io::Result<Self> {
        Ok(Self(()))
    }
}

impl TryFrom<(&File, u32)> for FilePermissionsModeSet {
    type Error = io::Error;

    fn try_from((_file, _mode): (&File, u32)) -> io::Result<Self> {
        Ok(Self(()))
    }
}

impl TryFrom<(&Path, u32)> for DirAllCreatedWithMode {
    type Error = io::Error;

    fn try_from((path, _mode): (&Path, u32)) -> io::Result<Self> {
        std::fs::create_dir_all(path)?;
        Ok(Self(()))
    }
}

impl From<(&mut OpenOptions, u32)> for CreateModeApplied {
    fn from((_options, _mode): (&mut OpenOptions, u32)) -> Self {
        Self(())
    }
}

impl TryFrom<&Path> for ParentDirSynced {
    type Error = io::Error;

    fn try_from(_parent: &Path) -> io::Result<Self> {
        Ok(Self(()))
    }
}

impl From<(&mut OpenOptions, bool)> for RegularOpenFlagsApplied {
    fn from((_options, _follow_symlinks): (&mut OpenOptions, bool)) -> Self {
        Self(())
    }
}

impl From<&Path> for IsExecutable {
    fn from(path: &Path) -> Self {
        Self(path.is_file())
    }
}

impl From<(&Path, &str)> for ExecutableCandidates {
    fn from((directory, command): (&Path, &str)) -> Self {
        Self(vec![directory.join(command)])
    }
}

impl From<()> for HomeDir {
    fn from((): ()) -> Self {
        Self(
            ["HOME", "USERPROFILE"]
                .into_iter()
                .find_map(|key| std::env::var_os(key).filter(|value| !value.is_empty()))
                .map(PathBuf::from),
        )
    }
}

impl From<()> for FallbackExecutableDirs {
    fn from((): ()) -> Self {
        Self(&[])
    }
}

impl From<&str> for FileUrlPath {
    fn from(decoded: &str) -> Self {
        let path = PathBuf::from(decoded);
        Self(path.is_absolute().then_some(path))
    }
}
