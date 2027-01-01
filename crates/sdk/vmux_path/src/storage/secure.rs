use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use crate::platform::{
    CreateModeApplied, DirAllCreatedWithMode, FilePermissionsModeSet, PermissionsModeSet,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecurePath(pub PathBuf);

impl SecurePath {
    pub const PRIVATE_DIR_MODE: u32 = 0o700;
    pub const PRIVATE_FILE_MODE: u32 = 0o600;
}

#[derive(Clone, Copy, Debug)]
pub struct PrivateDirEnsured;

impl TryFrom<&Path> for PrivateDirEnsured {
    type Error = io::Error;

    fn try_from(path: &Path) -> io::Result<Self> {
        DirAllCreatedWithMode::try_from((path, SecurePath::PRIVATE_DIR_MODE))?;
        Ok(Self)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct FileModeSet;

impl TryFrom<(&Path, u32)> for FileModeSet {
    type Error = io::Error;

    fn try_from((path, mode): (&Path, u32)) -> io::Result<Self> {
        PermissionsModeSet::try_from((path, mode))?;
        Ok(Self)
    }
}

impl TryFrom<(&File, u32)> for FileModeSet {
    type Error = io::Error;

    fn try_from((file, mode): (&File, u32)) -> io::Result<Self> {
        FilePermissionsModeSet::try_from((file, mode))?;
        Ok(Self)
    }
}

#[derive(Clone, Copy, Debug)]
pub struct PrivateCreateMode;

impl From<&mut OpenOptions> for PrivateCreateMode {
    fn from(options: &mut OpenOptions) -> Self {
        let _ = CreateModeApplied::from((options, SecurePath::PRIVATE_FILE_MODE));
        Self
    }
}

impl From<&Path> for SecurePath {
    fn from(path: &Path) -> Self {
        Self(path.to_path_buf())
    }
}

impl From<PathBuf> for SecurePath {
    fn from(path: PathBuf) -> Self {
        Self(path)
    }
}

impl From<SecurePath> for PathBuf {
    fn from(path: SecurePath) -> Self {
        path.0
    }
}

impl AsRef<Path> for SecurePath {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    #[test]
    fn ensure_private_dir_creates_nested_directory_and_tightens_existing_mode() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("outer/inner");

        PrivateDirEnsured::try_from(nested.as_path()).unwrap();
        assert!(nested.is_dir());

        #[cfg(unix)]
        {
            assert_eq!(
                fs::metadata(&nested).unwrap().permissions().mode() & 0o777,
                0o700
            );
            fs::set_permissions(&nested, fs::Permissions::from_mode(0o755)).unwrap();
            PrivateDirEnsured::try_from(nested.as_path()).unwrap();
            assert_eq!(
                fs::metadata(&nested).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
    }

    #[test]
    fn restrict_file_and_open_options_apply_expected_modes() {
        let root = tempfile::tempdir().unwrap();
        let restricted_dir = root.path().join("dir");
        fs::create_dir(&restricted_dir).unwrap();
        let restricted_file = restricted_dir.join("token");
        fs::write(&restricted_file, b"secret").unwrap();

        FileModeSet::try_from((restricted_dir.as_path(), SecurePath::PRIVATE_DIR_MODE)).unwrap();
        FileModeSet::try_from((restricted_file.as_path(), SecurePath::PRIVATE_FILE_MODE)).unwrap();

        let created_path = restricted_dir.join("created");
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        let _ = PrivateCreateMode::from(&mut options);
        let file = options.open(&created_path).unwrap();
        FileModeSet::try_from((&file, 0o600)).unwrap();

        #[cfg(unix)]
        {
            assert_eq!(
                fs::metadata(&restricted_dir).unwrap().permissions().mode() & 0o777,
                0o700
            );
            assert_eq!(
                fs::metadata(&restricted_file).unwrap().permissions().mode() & 0o777,
                0o600
            );
            assert_eq!(
                fs::metadata(&created_path).unwrap().permissions().mode() & 0o777,
                0o600
            );
        }
    }
}
