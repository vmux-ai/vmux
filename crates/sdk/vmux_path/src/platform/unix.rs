use std::env;
use std::ffi::OsString;
use std::fs::{self, DirBuilder, File, OpenOptions, Permissions};
use std::io;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use super::{
    CreateModeApplied, DirAllCreatedWithMode, ExecutableLookup, FallbackExecutableDirs,
    FilePermissionsModeSet, FileUrlPath, HomeDir, IsExecutable, ParentDirSynced,
    PermissionsModeSet, RegularOpenFlagsApplied,
};
use crate::{EnvText, UserConfigDir};

struct UnixEnvValue(Option<OsString>);

impl From<&str> for UnixEnvValue {
    fn from(key: &str) -> Self {
        Self(env::var_os(key).filter(|value| !value.is_empty()))
    }
}

impl TryFrom<(&Path, u32)> for PermissionsModeSet {
    type Error = io::Error;

    fn try_from((path, mode): (&Path, u32)) -> io::Result<Self> {
        fs::set_permissions(path, Permissions::from_mode(mode))?;
        Ok(Self(()))
    }
}

impl TryFrom<(&File, u32)> for FilePermissionsModeSet {
    type Error = io::Error;

    fn try_from((file, mode): (&File, u32)) -> io::Result<Self> {
        file.set_permissions(Permissions::from_mode(mode))?;
        Ok(Self(()))
    }
}

impl TryFrom<(&Path, u32)> for DirAllCreatedWithMode {
    type Error = io::Error;

    fn try_from((path, mode): (&Path, u32)) -> io::Result<Self> {
        DirBuilder::new().recursive(true).mode(mode).create(path)?;
        fs::set_permissions(path, Permissions::from_mode(mode))?;
        Ok(Self(()))
    }
}

impl From<(&mut OpenOptions, u32)> for CreateModeApplied {
    fn from((options, mode): (&mut OpenOptions, u32)) -> Self {
        options.mode(mode);
        Self(())
    }
}

impl TryFrom<&Path> for ParentDirSynced {
    type Error = io::Error;

    fn try_from(parent: &Path) -> io::Result<Self> {
        File::open(parent)?.sync_all()?;
        Ok(Self(()))
    }
}

impl From<(&mut OpenOptions, bool)> for RegularOpenFlagsApplied {
    fn from((options, follow_symlinks): (&mut OpenOptions, bool)) -> Self {
        let flags = if follow_symlinks {
            libc::O_NONBLOCK
        } else {
            libc::O_NOFOLLOW | libc::O_NONBLOCK
        };
        options.custom_flags(flags);
        Self(())
    }
}

impl From<&Path> for IsExecutable {
    fn from(path: &Path) -> Self {
        Self(
            path.is_file()
                && path
                    .metadata()
                    .map(|metadata| metadata.permissions().mode() & 0o111 != 0)
                    .unwrap_or(false),
        )
    }
}

impl From<ExecutableLookup<'_>> for Vec<PathBuf> {
    fn from(ExecutableLookup(directory, command): ExecutableLookup<'_>) -> Self {
        vec![directory.join(command)]
    }
}

impl From<()> for HomeDir {
    fn from((): ()) -> Self {
        Self(UnixEnvValue::from("HOME").0.map(PathBuf::from))
    }
}

impl From<()> for UserConfigDir {
    fn from((): ()) -> Self {
        Self(
            UnixEnvValue::from("XDG_CONFIG_HOME")
                .0
                .map(PathBuf::from)
                .or_else(|| HomeDir::from(()).0.map(|home| home.join(".config"))),
        )
    }
}

impl From<&str> for EnvText {
    fn from(key: &str) -> Self {
        Self(
            UnixEnvValue::from(key)
                .0
                .and_then(|value| value.into_string().ok()),
        )
    }
}

impl From<()> for FallbackExecutableDirs {
    fn from((): ()) -> Self {
        Self(&["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin", "/bin"])
    }
}

impl From<&str> for FileUrlPath {
    fn from(decoded: &str) -> Self {
        let path = PathBuf::from(decoded);
        Self(path.is_absolute().then_some(path))
    }
}
