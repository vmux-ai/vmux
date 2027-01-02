use std::env;
use std::fs::{self, File, OpenOptions};
use std::io;
use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
use std::path::{Path, PathBuf};

use super::{
    CreateModeApplied, DirAllCreatedWithMode, ExecutableLookup, FallbackExecutableDirs,
    FilePermissionsModeSet, FileUrlPath, HomeDir, IsExecutable, ParentDirSynced,
    PermissionsModeSet, RegularOpenFlagsApplied, WindowsExecutableLookup,
};
use crate::windows_path::{WindowsHomeEnv, WindowsPathExt, WindowsPathValidator};
use crate::{EnvText, UserConfigDir};

const FILE_FLAG_OPEN_REPARSE_POINT: u32 = 0x0020_0000;
const FILE_ATTRIBUTE_DIRECTORY: u32 = 0x0000_0010;

struct WindowsEnvValue(Option<String>);

impl From<&str> for WindowsEnvValue {
    fn from(key: &str) -> Self {
        Self(env::var(key).ok())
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
    fn from((options, follow_symlinks): (&mut OpenOptions, bool)) -> Self {
        if !follow_symlinks {
            options.custom_flags(FILE_FLAG_OPEN_REPARSE_POINT);
        }
        Self(())
    }
}

impl From<&Path> for IsExecutable {
    fn from(path: &Path) -> Self {
        let Ok(metadata) = fs::metadata(path) else {
            return Self(false);
        };
        if metadata.file_attributes() & FILE_ATTRIBUTE_DIRECTORY != 0 {
            return Self(false);
        }
        let pathext = WindowsEnvValue::from("PATHEXT").0;
        Self::from((WindowsPathExt(pathext.as_deref()), path))
    }
}

impl From<ExecutableLookup<'_>> for Vec<PathBuf> {
    fn from(ExecutableLookup(directory, command): ExecutableLookup<'_>) -> Self {
        let pathext = WindowsEnvValue::from("PATHEXT").0;
        Self::from(WindowsExecutableLookup(
            WindowsPathExt(pathext.as_deref()),
            directory,
            command,
        ))
    }
}

impl From<()> for HomeDir {
    fn from((): ()) -> Self {
        let userprofile = WindowsEnvValue::from("USERPROFILE").0;
        let homedrive = WindowsEnvValue::from("HOMEDRIVE").0;
        let homepath = WindowsEnvValue::from("HOMEPATH").0;
        let home = WindowsEnvValue::from("HOME").0;
        Self(Option::<PathBuf>::from(WindowsHomeEnv {
            userprofile: userprofile.as_deref(),
            homedrive: homedrive.as_deref(),
            homepath: homepath.as_deref(),
            home: home.as_deref(),
        }))
    }
}

impl From<()> for UserConfigDir {
    fn from((): ()) -> Self {
        Self(
            WindowsEnvValue::from("APPDATA")
                .0
                .filter(|value| !value.is_empty())
                .map(PathBuf::from),
        )
    }
}

impl From<&str> for EnvText {
    fn from(key: &str) -> Self {
        Self(
            WindowsEnvValue::from(key)
                .0
                .filter(|value| !value.is_empty()),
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
        let Some(raw) = Option::<String>::from(WindowsPathValidator(decoded)) else {
            return Self(None);
        };
        let path = PathBuf::from(raw);
        Self(path.is_absolute().then_some(path))
    }
}
