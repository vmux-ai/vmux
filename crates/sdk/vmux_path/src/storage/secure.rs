use std::fs::{File, OpenOptions};
use std::io;
use std::path::{Path, PathBuf};

use crate::platform::{
    CreateModeApplied, DirAllCreatedWithMode, FilePermissionsModeSet, PermissionsModeSet,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SecurePath(PathBuf);

impl SecurePath {
    pub const PRIVATE_DIR_MODE: u32 = 0o700;
    pub const PRIVATE_FILE_MODE: u32 = 0o600;

    pub fn ensure_private_dir(path: impl AsRef<Path>) -> io::Result<()> {
        Self::ensure_dir_with_mode(path, Self::PRIVATE_DIR_MODE)
    }

    pub fn ensure_private_parent(path: impl AsRef<Path>) -> io::Result<()> {
        let Some(parent) = path
            .as_ref()
            .parent()
            .filter(|parent| !parent.as_os_str().is_empty())
        else {
            return Ok(());
        };
        Self::ensure_private_dir(parent)
    }

    pub fn ensure_dir_with_mode(path: impl AsRef<Path>, mode: u32) -> io::Result<()> {
        DirAllCreatedWithMode::try_from((path.as_ref(), mode)).map(|_| ())
    }

    pub fn restrict_dir(path: impl AsRef<Path>) -> io::Result<()> {
        Self::set_mode(path, Self::PRIVATE_DIR_MODE)
    }

    pub fn restrict_file(path: impl AsRef<Path>) -> io::Result<()> {
        Self::set_mode(path, Self::PRIVATE_FILE_MODE)
    }

    pub fn set_mode(path: impl AsRef<Path>, mode: u32) -> io::Result<()> {
        PermissionsModeSet::try_from((path.as_ref(), mode)).map(|_| ())
    }

    pub fn set_file_mode(file: &File, mode: u32) -> io::Result<()> {
        FilePermissionsModeSet::try_from((file, mode)).map(|_| ())
    }

    pub fn apply_create_mode(options: &mut OpenOptions, mode: u32) {
        let _ = CreateModeApplied::from((options, mode));
    }

    pub fn apply_private_create_mode(options: &mut OpenOptions) {
        let _ = CreateModeApplied::from((options, Self::PRIVATE_FILE_MODE));
    }

    pub fn as_path(&self) -> &Path {
        &self.0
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
        self.as_path()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn ensure_private_dir_creates_nested_directory_and_tightens_existing_mode() {
        let root = tempfile::tempdir().unwrap();
        let nested = root.path().join("outer/inner");

        SecurePath::ensure_private_dir(&nested).unwrap();
        assert!(nested.is_dir());

        #[cfg(unix)]
        {
            assert_eq!(
                std::fs::metadata(&nested).unwrap().permissions().mode() & 0o777,
                0o700
            );
            std::fs::set_permissions(&nested, std::fs::Permissions::from_mode(0o755)).unwrap();
            SecurePath::ensure_private_dir(&nested).unwrap();
            assert_eq!(
                std::fs::metadata(&nested).unwrap().permissions().mode() & 0o777,
                0o700
            );
        }
    }

    #[test]
    fn ensure_private_parent_handles_nested_and_bare_paths() {
        let root = tempfile::tempdir().unwrap();
        let target = root.path().join("secrets/credentials.json");

        SecurePath::ensure_private_parent(&target).unwrap();
        assert!(root.path().join("secrets").is_dir());
        #[cfg(unix)]
        assert_eq!(
            std::fs::metadata(root.path().join("secrets"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o700
        );

        SecurePath::ensure_private_parent(Path::new("standalone.json")).unwrap();
    }

    #[test]
    fn restrict_file_and_open_options_apply_expected_modes() {
        let root = tempfile::tempdir().unwrap();
        let restricted_dir = root.path().join("dir");
        std::fs::create_dir(&restricted_dir).unwrap();
        let restricted_file = restricted_dir.join("token");
        std::fs::write(&restricted_file, b"secret").unwrap();

        SecurePath::restrict_dir(&restricted_dir).unwrap();
        SecurePath::restrict_file(&restricted_file).unwrap();

        let created_path = restricted_dir.join("created");
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        SecurePath::apply_private_create_mode(&mut options);
        let file = options.open(&created_path).unwrap();
        SecurePath::set_file_mode(&file, 0o600).unwrap();

        #[cfg(unix)]
        {
            assert_eq!(
                std::fs::metadata(&restricted_dir)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o700
            );
            assert_eq!(
                std::fs::metadata(&restricted_file)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
            assert_eq!(
                std::fs::metadata(&created_path)
                    .unwrap()
                    .permissions()
                    .mode()
                    & 0o777,
                0o600
            );
        }
    }
}
