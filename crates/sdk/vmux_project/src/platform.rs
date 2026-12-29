use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[cfg(not(any(unix, target_os = "windows")))]
pub(crate) use fallback::FallbackProjectPlatformPlugin as ProjectPlatformPlugin;
#[cfg(unix)]
pub(crate) use unix::UnixProjectPlatformPlugin as ProjectPlatformPlugin;
#[cfg(target_os = "windows")]
pub(crate) use windows::WindowsProjectPlatformPlugin as ProjectPlatformPlugin;

use crate::Error;

#[cfg(not(any(unix, target_os = "windows")))]
mod fallback;
#[cfg(unix)]
mod unix;
#[cfg(target_os = "windows")]
mod windows;
#[cfg(any(target_os = "windows", test))]
mod windows_path;

pub(crate) const MAX_STORE_BYTES: u64 = 16 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ProjectStoreFile(pub(crate) String);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct CanonicalRoot(pub(crate) PathBuf);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RootMatch(pub(crate) bool);

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct RelativeRootPath(pub(crate) Option<PathBuf>);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PathSymlinkStatus(pub(crate) bool);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct DirectorySymlink;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EnsuredDirectory;

impl TryFrom<&Path> for EnsuredDirectory {
    type Error = Error;

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        fs::create_dir_all(path)
            .map(|()| Self)
            .map_err(|error| Error::Unavailable(error.to_string()))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ImportedDirectoryLink(pub(crate) PathBuf);

impl TryFrom<(&Path, &Path)> for ImportedDirectoryLink {
    type Error = Error;

    fn try_from((root, selected): (&Path, &Path)) -> Result<Self, Self::Error> {
        let imports = root.join("imported");
        fs::create_dir_all(&imports).map_err(|error| Error::Unavailable(error.to_string()))?;
        let name = selected
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or(Error::InvalidName)?;
        for suffix in 1..=999 {
            let candidate = if suffix == 1 {
                imports.join(name)
            } else {
                imports.join(format!("{name}-{suffix}"))
            };
            if candidate.canonicalize().ok().as_deref() == Some(selected) {
                return Ok(Self(candidate));
            }
            if fs::symlink_metadata(&candidate).is_ok() {
                continue;
            }
            DirectorySymlink::try_from((selected, candidate.as_path()))?;
            return Ok(Self(candidate));
        }
        Err(Error::Duplicate)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ImportedAliases(pub(crate) Vec<PathBuf>);

impl TryFrom<(&Path, &Path, &vmux_path::PathIdentity)> for ImportedAliases {
    type Error = Error;

    fn try_from(
        (root, imports, directory): (&Path, &Path, &vmux_path::PathIdentity),
    ) -> Result<Self, Self::Error> {
        let entries = match fs::read_dir(imports) {
            Ok(entries) => entries,
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::NotFound | io::ErrorKind::NotADirectory
                ) =>
            {
                return Ok(Self(Vec::new()));
            }
            Err(error) => return Err(Error::Unavailable(error.to_string())),
        };
        let mut paths = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| Error::Unavailable(error.to_string()))?;
            let path = entry.path();
            let Ok(target) = fs::read_link(&path) else {
                continue;
            };
            let target = if target.is_absolute() {
                target
            } else {
                imports.join(target)
            };
            let resolved_target = CanonicalRoot::from(target.as_path()).0;
            let resolved_dir = CanonicalRoot::from(directory.as_path()).0;
            if !RootMatch::from((resolved_target.as_path(), resolved_dir.as_path())).0 {
                continue;
            }
            if let Some(relative) = RelativeRootPath::from((root, path.as_path())).0 {
                paths.push(relative);
            }
        }
        Ok(Self(paths))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::ffi::CString;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn read_to_string_rejects_symlink_fifo_and_oversized_files() {
        let dir = tempfile::tempdir().unwrap();
        let missing = dir.path().join(".projects.ron");
        assert_eq!(
            ProjectStoreFile::try_from(missing.as_path())
                .unwrap_err()
                .kind(),
            io::ErrorKind::NotFound
        );

        let regular = dir.path().join("ok.ron");
        fs::write(&regular, "(version: 1)").unwrap();
        assert_eq!(
            ProjectStoreFile::try_from(regular.as_path()).unwrap().0,
            "(version: 1)"
        );

        let oversized = dir.path().join("huge.ron");
        fs::write(&oversized, vec![b'a'; MAX_STORE_BYTES as usize + 1]).unwrap();
        assert_eq!(
            ProjectStoreFile::try_from(oversized.as_path())
                .unwrap_err()
                .kind(),
            io::ErrorKind::InvalidData
        );

        #[cfg(unix)]
        {
            let link = dir.path().join("link.ron");
            symlink(&regular, &link).unwrap();
            assert!(ProjectStoreFile::try_from(link.as_path()).is_err());

            let fifo = dir.path().join("pipe.ron");
            let name = CString::new(fifo.as_os_str().as_encoded_bytes()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(name.as_ptr(), 0o600) }, 0);
            assert!(ProjectStoreFile::try_from(fifo.as_path()).is_err());
        }
    }
}
