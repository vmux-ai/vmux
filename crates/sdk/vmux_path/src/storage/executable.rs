use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::platform::{Host, PathPlatform};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Executable(PathBuf);

impl Executable {
    pub fn at(path: impl Into<PathBuf>) -> Option<Self> {
        let path = path.into();
        Host::is_executable(&path).then_some(Self(path))
    }

    pub fn search_paths() -> Vec<PathBuf> {
        let mut paths = Vec::new();
        if let Some(path) = std::env::var_os("PATH") {
            for directory in std::env::split_paths(&path) {
                if !directory.as_os_str().is_empty() && !paths.contains(&directory) {
                    paths.push(directory);
                }
            }
        }
        if let Some(home) = Host::home_dir() {
            for directory in [home.join(".local/bin"), home.join(".cargo/bin")] {
                if !paths.contains(&directory) {
                    paths.push(directory);
                }
            }
        }
        for directory in Host::fallback_executable_dirs() {
            let directory = PathBuf::from(directory);
            if !paths.contains(&directory) {
                paths.push(directory);
            }
        }
        paths
    }

    pub fn path_env() -> OsString {
        std::env::join_paths(Self::search_paths())
            .unwrap_or_else(|_| std::env::var_os("PATH").unwrap_or_default())
    }

    pub fn find(command: &str) -> Option<Self> {
        if command.contains('/') || command.contains('\\') {
            return Self::at(command);
        }
        Self::search_paths()
            .into_iter()
            .flat_map(|directory| Host::executable_candidates(&directory, command))
            .find(|path| Host::is_executable(path))
            .map(Self)
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }

    pub fn into_path(self) -> PathBuf {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn search_paths_include_standard_fallbacks() {
        let paths = Executable::search_paths();
        #[cfg(unix)]
        {
            assert!(paths.contains(&PathBuf::from("/opt/homebrew/bin")));
            assert!(paths.contains(&PathBuf::from("/usr/local/bin")));
            assert!(paths.contains(&PathBuf::from("/usr/bin")));
            assert!(paths.contains(&PathBuf::from("/bin")));
        }
        assert!(!paths.is_empty());
        assert!(!Executable::path_env().is_empty());
    }

    #[test]
    fn finds_an_executable_and_rejects_non_executable_files() {
        let temp = tempfile::tempdir().unwrap();
        let runnable = temp.path().join("fake-cli");
        let plain = temp.path().join("not-exec");
        std::fs::write(&runnable, b"").unwrap();
        std::fs::write(&plain, b"").unwrap();
        #[cfg(unix)]
        {
            std::fs::set_permissions(&runnable, std::fs::Permissions::from_mode(0o755)).unwrap();
            std::fs::set_permissions(&plain, std::fs::Permissions::from_mode(0o644)).unwrap();
        }

        assert_eq!(
            Executable::at(&runnable).map(Executable::into_path),
            Some(runnable)
        );
        #[cfg(unix)]
        assert!(Executable::at(&plain).is_none());
    }
}
