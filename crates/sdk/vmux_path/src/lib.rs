use std::path::{Component, Path, PathBuf};

pub use file_url::FileUrl;
pub use navigation::NavigationText;
pub use storage::atomic::{AtomicFile, AtomicPublication};
pub use storage::bounded::{BoundedFile, FileLock};
pub use storage::codec::FileCodecError;
pub use storage::executable::Executable;
pub use storage::fs::{
    AppendFile, CanonicalPath, CreatedNewFile, DirectoryEntries, DirectoryTreeCreated,
    DirectoryTreeRemoved, EntryMetadata, EntryRenamed, FileRemoved, LinkMetadata, ReadOnlyFile,
};
pub use storage::git_worktree::GitCheckoutRoot;
pub use storage::secure::SecurePath;
pub use windows_path::{
    WindowsHomeEnv, WindowsPath, WindowsPathExt, WindowsPathKind, WindowsPathValidator,
};

use platform::HomeDir;

mod file_url;
mod navigation;
mod platform;
mod storage;
mod windows_path;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserHome(PathBuf);

impl UserHome {
    pub fn current() -> Option<Self> {
        HomeDir::from(()).0.map(Self)
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for UserHome {
    fn as_ref(&self) -> &Path {
        self.as_path()
    }
}

impl From<UserHome> for PathBuf {
    fn from(home: UserHome) -> Self {
        home.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserConfigDir(pub Option<PathBuf>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnvText(pub Option<String>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayPath(String);

impl DisplayPath {
    pub fn project(path: impl AsRef<Path>) -> String {
        Self::project_with_home(path.as_ref(), HomeDir::from(()).0.as_deref()).0
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    fn project_with_home(path: &Path, home: Option<&Path>) -> Self {
        if let Some(home) = home {
            if let Ok(relative) = path.strip_prefix(home.join(".vmux/projects")) {
                let relative = relative.strip_prefix("github.com").unwrap_or(relative);
                return Self(relative.to_string_lossy().into_owned());
            }
            if let Ok(relative) = path.strip_prefix(home) {
                return Self(Path::new("~").join(relative).to_string_lossy().into_owned());
            }
        }
        Self(path.to_string_lossy().into_owned())
    }
}

impl std::fmt::Display for DisplayPath {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(&self.0)
    }
}

impl From<DisplayPath> for String {
    fn from(path: DisplayPath) -> Self {
        path.0
    }
}

impl AsRef<str> for DisplayPath {
    fn as_ref(&self) -> &str {
        self.as_str()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PathIdentity(PathBuf);

impl PathIdentity {
    pub fn resolve(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref();
        let anchored = if path.is_absolute() {
            path.to_path_buf()
        } else if let Ok(cwd) = std::env::current_dir() {
            cwd.join(path)
        } else {
            path.to_path_buf()
        };
        if let Ok(canonical) = anchored.canonicalize() {
            return Self(canonical);
        }
        if let Some(resolved) =
            storage::symlink::SymlinkResolver(&anchored).resolve_through_existing_ancestor()
        {
            return Self(resolved);
        }
        let normalized = Self::normalize(&anchored);
        let mut suffix = Vec::new();
        let mut current = normalized.as_path();
        while let Some(name) = current.file_name() {
            suffix.push(name.to_os_string());
            let Some(parent) = current.parent() else {
                break;
            };
            if let Ok(mut canonical) = parent.canonicalize() {
                for part in suffix.into_iter().rev() {
                    canonical.push(part);
                }
                return Self(canonical);
            }
            current = parent;
        }
        Self(normalized)
    }

    pub fn lexical(path: impl AsRef<Path>) -> Self {
        Self(Self::normalize(path.as_ref()))
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }

    fn normalize(path: &Path) -> PathBuf {
        let mut normalized = PathBuf::new();
        for component in path.components() {
            match component {
                Component::CurDir => {}
                Component::ParentDir => match normalized.components().next_back() {
                    Some(Component::Normal(_)) => {
                        normalized.pop();
                    }
                    Some(Component::ParentDir) | None if !path.is_absolute() => {
                        normalized.push("..");
                    }
                    _ => {}
                },
                _ => normalized.push(component.as_os_str()),
            }
        }
        normalized
    }

    fn through_existing_ancestor(path: &Path) -> Result<Self, ScopedPathError> {
        storage::symlink::SymlinkResolver(path)
            .resolve_through_existing_ancestor()
            .map(Self)
            .ok_or(ScopedPathError::TooManySymlinks)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopedPath(PathIdentity);

impl ScopedPath {
    pub fn resolve(
        root: impl AsRef<Path>,
        path: impl AsRef<Path>,
    ) -> Result<Self, ScopedPathError> {
        let path = path.as_ref();
        if path
            .components()
            .any(|component| component == Component::ParentDir)
        {
            return Err(ScopedPathError::ParentTraversal);
        }

        let raw_root = root.as_ref();
        if raw_root.as_os_str().is_empty() {
            return Err(ScopedPathError::OutsideRoot);
        }
        let root = PathIdentity::through_existing_ancestor(raw_root)?;
        if root.as_path().as_os_str().is_empty() || !root.as_path().is_absolute() {
            return Err(ScopedPathError::OutsideRoot);
        }
        let candidate = if path.is_absolute() {
            PathIdentity::through_existing_ancestor(path)?
        } else {
            PathIdentity::through_existing_ancestor(&root.as_path().join(path))?
        };
        if !candidate.as_path().starts_with(root.as_path()) {
            return Err(ScopedPathError::OutsideRoot);
        }
        Ok(Self(candidate))
    }

    pub fn as_path(&self) -> &Path {
        self.0.as_path()
    }
}

impl From<ScopedPath> for PathBuf {
    fn from(path: ScopedPath) -> Self {
        path.0.into()
    }
}

impl AsRef<Path> for ScopedPath {
    fn as_ref(&self) -> &Path {
        self.as_path()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ScopedPathError {
    #[error("path contains parent traversal")]
    ParentTraversal,
    #[error("path is outside root")]
    OutsideRoot,
    #[error("too many symbolic link levels")]
    TooManySymlinks,
}

impl AsRef<Path> for PathIdentity {
    fn as_ref(&self) -> &Path {
        self.as_path()
    }
}

impl From<&Path> for PathIdentity {
    fn from(path: &Path) -> Self {
        Self::resolve(path)
    }
}

impl From<PathBuf> for PathIdentity {
    fn from(path: PathBuf) -> Self {
        Self::resolve(path)
    }
}

impl From<PathIdentity> for PathBuf {
    fn from(identity: PathIdentity) -> Self {
        identity.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_leaf_uses_canonical_parent() {
        let directory = std::env::current_dir().unwrap();
        let parent = directory.canonicalize().unwrap();

        assert_eq!(
            PathIdentity::resolve(directory.join("missing")).as_path(),
            parent.join("missing")
        );
    }

    #[test]
    fn relative_parent_components_are_normalized() {
        assert_eq!(
            PathIdentity::normalize(Path::new("a/b/../c")),
            Path::new("a/c")
        );
        assert_eq!(
            PathIdentity::normalize(Path::new("../../a")),
            Path::new("../../a")
        );
    }

    #[test]
    fn project_display_paths_remove_managed_prefixes() {
        let home = Path::new("/Users/me");

        assert_eq!(
            DisplayPath::project_with_home(
                Path::new("/Users/me/.vmux/projects/github.com/vmux-ai/vmux-cloud/.worktrees/one"),
                Some(home),
            )
            .as_str(),
            "vmux-ai/vmux-cloud/.worktrees/one"
        );
        assert_eq!(
            DisplayPath::project_with_home(
                Path::new("/Users/me/.vmux/projects/gitlab.com/team/project"),
                Some(home),
            )
            .as_str(),
            "gitlab.com/team/project"
        );
        assert_eq!(
            DisplayPath::project_with_home(Path::new("/Users/me/Projects/local"), Some(home))
                .as_str(),
            "~/Projects/local"
        );
    }

    #[test]
    fn scoped_path_accepts_relative_and_absolute_children() {
        let directory = tempfile::tempdir().unwrap();
        let child = directory.path().join("child");
        let expected = directory.path().canonicalize().unwrap().join("child");

        assert_eq!(
            ScopedPath::resolve(directory.path(), "child")
                .unwrap()
                .as_path(),
            expected
        );
        assert_eq!(
            ScopedPath::resolve(directory.path(), &child)
                .unwrap()
                .as_path(),
            expected
        );
    }

    #[test]
    fn scoped_path_rejects_parent_traversal() {
        let directory = tempfile::tempdir().unwrap();

        assert_eq!(
            ScopedPath::resolve(directory.path(), "../outside"),
            Err(ScopedPathError::ParentTraversal)
        );
    }

    #[cfg(unix)]
    #[test]
    fn scoped_path_rejects_symlink_escape_for_missing_leaf() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink(outside.path(), root.path().join("escape")).unwrap();

        assert_eq!(
            ScopedPath::resolve(root.path(), "escape/missing"),
            Err(ScopedPathError::OutsideRoot)
        );
    }

    #[cfg(unix)]
    #[test]
    fn scoped_path_rejects_dangling_symlink_escape() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let missing_target = outside.path().join("nonexistent-target");
        std::os::unix::fs::symlink(&missing_target, root.path().join("dangling")).unwrap();

        assert_eq!(
            ScopedPath::resolve(root.path(), "dangling"),
            Err(ScopedPathError::OutsideRoot)
        );
        assert_eq!(
            ScopedPath::resolve(root.path(), "dangling/child"),
            Err(ScopedPathError::OutsideRoot)
        );
    }

    #[cfg(unix)]
    #[test]
    fn scoped_path_rejects_symlink_parent_dir_escape() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let outside_sub = outside.path().join("sub");
        std::fs::create_dir(&outside_sub).unwrap();
        std::os::unix::fs::symlink(&outside_sub, root.path().join("escape")).unwrap();
        std::os::unix::fs::symlink("escape/../secret", root.path().join("trick")).unwrap();
        std::os::unix::fs::symlink("escape/..", root.path().join("parent_link")).unwrap();

        assert_eq!(
            ScopedPath::resolve(root.path(), "trick"),
            Err(ScopedPathError::OutsideRoot)
        );
        assert_eq!(
            ScopedPath::resolve(root.path(), "parent_link/secret"),
            Err(ScopedPathError::OutsideRoot)
        );
    }

    #[cfg(unix)]
    #[test]
    fn scoped_path_rejects_symlink_loop_and_deep_chain() {
        let root = tempfile::tempdir().unwrap();
        std::os::unix::fs::symlink("loop_b", root.path().join("loop_a")).unwrap();
        std::os::unix::fs::symlink("loop_a", root.path().join("loop_b")).unwrap();

        assert_eq!(
            ScopedPath::resolve(root.path(), "loop_a"),
            Err(ScopedPathError::TooManySymlinks)
        );
        assert_eq!(
            ScopedPath::resolve(root.path(), "loop_a/child"),
            Err(ScopedPathError::TooManySymlinks)
        );

        let outside = tempfile::tempdir().unwrap();
        for index in 0..41 {
            let target = format!("hop_{}", index + 1);
            std::os::unix::fs::symlink(target, root.path().join(format!("hop_{index}"))).unwrap();
        }
        std::os::unix::fs::symlink(outside.path().join("secret"), root.path().join("hop_41"))
            .unwrap();

        assert_eq!(
            ScopedPath::resolve(root.path(), "hop_0"),
            Err(ScopedPathError::TooManySymlinks)
        );
    }

    #[test]
    fn scoped_path_rejects_empty_and_unresolved_relative_roots() {
        assert_eq!(
            ScopedPath::resolve("", "/etc/passwd"),
            Err(ScopedPathError::OutsideRoot)
        );
        assert_eq!(
            ScopedPath::resolve("", "child"),
            Err(ScopedPathError::OutsideRoot)
        );
        assert_eq!(
            ScopedPath::resolve("nonexistent-relative-root-vmux", "/etc/passwd"),
            Err(ScopedPathError::OutsideRoot)
        );
    }
}
