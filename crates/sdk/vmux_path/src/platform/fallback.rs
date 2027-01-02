use std::env;
use std::ffi::OsString;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use super::{
    CreateModeApplied, DirAllCreatedWithMode, ExecutableLookup, FallbackExecutableDirs,
    FilePermissionsModeSet, FileUrlPath, HomeDir, IsExecutable, ParentDirSynced,
    PermissionsModeSet, RegularOpenFlagsApplied,
};
use crate::{EnvText, UserConfigDir};

struct FallbackEnvValue(Option<OsString>);

impl From<&str> for FallbackEnvValue {
    fn from(key: &str) -> Self {
        Self(env::var_os(key).filter(|value| !value.is_empty()))
    }
}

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
        fs::create_dir_all(path)?;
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

impl From<ExecutableLookup<'_>> for Vec<PathBuf> {
    fn from(ExecutableLookup(directory, command): ExecutableLookup<'_>) -> Self {
        vec![directory.join(command)]
    }
}

impl From<()> for HomeDir {
    fn from((): ()) -> Self {
        Self(
            ["HOME", "USERPROFILE"]
                .into_iter()
                .find_map(|key| FallbackEnvValue::from(key).0)
                .map(PathBuf::from),
        )
    }
}

impl From<()> for UserConfigDir {
    fn from((): ()) -> Self {
        Self(
            FallbackEnvValue::from("XDG_CONFIG_HOME")
                .0
                .map(PathBuf::from)
                .or_else(|| HomeDir::from(()).0.map(|home| home.join(".config"))),
        )
    }
}

impl From<&str> for EnvText {
    fn from(key: &str) -> Self {
        Self(
            FallbackEnvValue::from(key)
                .0
                .and_then(|value| value.into_string().ok()),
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
