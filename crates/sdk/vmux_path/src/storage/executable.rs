use std::env;
use std::ffi::OsString;
use std::path::{Path, PathBuf};

use crate::platform::{ExecutableCandidates, FallbackExecutableDirs, HomeDir, IsExecutable};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Executable(pub PathBuf);

#[derive(Clone, Copy, Debug)]
pub struct SystemPathEnv;

impl From<SystemPathEnv> for Option<OsString> {
    fn from(SystemPathEnv: SystemPathEnv) -> Self {
        env::var_os("PATH")
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ExecutableSearchPaths;

impl From<ExecutableSearchPaths> for Vec<PathBuf> {
    fn from(ExecutableSearchPaths: ExecutableSearchPaths) -> Self {
        let mut paths = Self::new();
        if let Some(path) = Option::<OsString>::from(SystemPathEnv) {
            for directory in env::split_paths(&path) {
                if !directory.as_os_str().is_empty() && !paths.contains(&directory) {
                    paths.push(directory);
                }
            }
        }
        if let Some(home) = HomeDir::from(()).0 {
            for directory in [home.join(".local/bin"), home.join(".cargo/bin")] {
                if !paths.contains(&directory) {
                    paths.push(directory);
                }
            }
        }
        for directory in FallbackExecutableDirs::from(()).0 {
            let directory = PathBuf::from(directory);
            if !paths.contains(&directory) {
                paths.push(directory);
            }
        }
        paths
    }
}

impl TryFrom<PathBuf> for Executable {
    type Error = ();

    fn try_from(path: PathBuf) -> Result<Self, Self::Error> {
        IsExecutable::from(path.as_path())
            .0
            .then_some(Self(path))
            .ok_or(())
    }
}

impl TryFrom<&Path> for Executable {
    type Error = ();

    fn try_from(path: &Path) -> Result<Self, Self::Error> {
        Self::try_from(path.to_path_buf())
    }
}

impl TryFrom<&str> for Executable {
    type Error = ();

    fn try_from(command: &str) -> Result<Self, Self::Error> {
        if command.contains('/') || command.contains('\\') {
            return Self::try_from(Path::new(command));
        }
        Vec::<PathBuf>::from(ExecutableSearchPaths)
            .into_iter()
            .flat_map(|directory| ExecutableCandidates::from((directory.as_path(), command)).0)
            .find(|path| IsExecutable::from(path.as_path()).0)
            .map(Self)
            .ok_or(())
    }
}

impl TryFrom<&String> for Executable {
    type Error = ();

    fn try_from(command: &String) -> Result<Self, Self::Error> {
        Self::try_from(command.as_str())
    }
}

impl From<Executable> for PathBuf {
    fn from(executable: Executable) -> Self {
        executable.0
    }
}

impl AsRef<Path> for Executable {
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
    fn search_paths_include_standard_fallbacks() {
        let paths = Vec::<PathBuf>::from(ExecutableSearchPaths);
        #[cfg(unix)]
        {
            assert!(paths.contains(&PathBuf::from("/opt/homebrew/bin")));
            assert!(paths.contains(&PathBuf::from("/usr/local/bin")));
            assert!(paths.contains(&PathBuf::from("/usr/bin")));
            assert!(paths.contains(&PathBuf::from("/bin")));
        }
        assert!(!paths.is_empty());
        assert!(!env::join_paths(&paths).unwrap_or_default().is_empty());
    }

    #[test]
    fn finds_an_executable_and_rejects_non_executable_files() {
        let temp = tempfile::tempdir().unwrap();
        let runnable = temp.path().join("fake-cli");
        let plain = temp.path().join("not-exec");
        fs::write(&runnable, b"").unwrap();
        fs::write(&plain, b"").unwrap();
        #[cfg(unix)]
        {
            fs::set_permissions(&runnable, fs::Permissions::from_mode(0o755)).unwrap();
            fs::set_permissions(&plain, fs::Permissions::from_mode(0o644)).unwrap();
        }

        assert_eq!(
            Executable::try_from(runnable.as_path())
                .ok()
                .map(PathBuf::from),
            Some(runnable)
        );
        #[cfg(unix)]
        assert!(Executable::try_from(plain.as_path()).is_err());
    }
}
