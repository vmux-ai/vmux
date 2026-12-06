use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};

pub use driver::atomic::{AtomicFile, AtomicPublication};
pub use driver::executable::Executable;
pub use driver::git_worktree::GitCheckoutRoot;
pub use file_url::FileUrl;
pub use navigation::NavigationText;
pub use url_presentation::UrlPresentation;

mod driver;
mod file_url;
mod navigation;
mod url_presentation;

pub struct DisplayPath;

impl DisplayPath {
    pub fn project(path: impl AsRef<Path>) -> String {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        Self::project_with_home(path.as_ref(), home.as_deref())
    }

    fn project_with_home(path: &Path, home: Option<&Path>) -> String {
        let Some(home) = home else {
            return path.to_string_lossy().into_owned();
        };
        let projects = home.join(".vmux/projects");
        if let Ok(relative) = path.strip_prefix(&projects) {
            let relative = relative.strip_prefix("github.com").unwrap_or(relative);
            return relative.to_string_lossy().into_owned();
        }
        if let Ok(relative) = path.strip_prefix(home) {
            return Path::new("~").join(relative).to_string_lossy().into_owned();
        }
        path.to_string_lossy().into_owned()
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PathIdentity(PathBuf);

impl PathIdentity {
    pub fn resolve(path: impl AsRef<Path>) -> Self {
        let path = path.as_ref();
        if let Ok(canonical) = path.canonicalize() {
            return Self(canonical);
        }

        if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
            && let Ok(canonical_parent) = parent.canonicalize()
        {
            return Self(canonical_parent.join(name));
        }
        Self(Self::normalize(path))
    }

    pub fn lexical(path: impl AsRef<Path>) -> Self {
        Self(Self::normalize(path.as_ref()))
    }

    pub fn as_path(&self) -> &Path {
        &self.0
    }

    pub fn into_path_buf(self) -> PathBuf {
        self.0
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
        if let Ok(canonical) = path.canonicalize() {
            return Ok(Self(canonical));
        }

        let mut resolved = PathBuf::new();
        let mut pending: Vec<OsString> = path
            .components()
            .rev()
            .map(|component| component.as_os_str().to_os_string())
            .collect();
        let mut hops = 0usize;

        while let Some(item) = pending.pop() {
            match Path::new(&item).components().next() {
                None | Some(Component::CurDir) => {}
                Some(Component::Prefix(_)) => {
                    resolved = PathBuf::from(&item);
                }
                Some(Component::RootDir) => {
                    if resolved
                        .components()
                        .next()
                        .is_some_and(|component| matches!(component, Component::Prefix(_)))
                    {
                        resolved.push(&item);
                    } else {
                        resolved = PathBuf::from(&item);
                    }
                }
                Some(Component::ParentDir) => match resolved.components().next_back() {
                    Some(Component::Normal(_)) => {
                        resolved.pop();
                    }
                    Some(Component::ParentDir) | None if !resolved.is_absolute() => {
                        resolved.push("..");
                    }
                    _ => {}
                },
                Some(Component::Normal(_)) => {
                    resolved.push(&item);
                    if let Some(target) = crate::driver::symlink::read_link_target(&resolved) {
                        hops += 1;
                        if hops > 40 {
                            return Err(ScopedPathError::TooManySymlinks);
                        }
                        if target.is_absolute() {
                            resolved.clear();
                        } else {
                            resolved.pop();
                        }
                        pending.extend(
                            target
                                .components()
                                .rev()
                                .map(|component| component.as_os_str().to_os_string()),
                        );
                    }
                }
            }
        }

        if let Ok(canonical) = resolved.canonicalize() {
            return Ok(Self(canonical));
        }

        let mut ancestor = resolved.as_path();
        let mut suffix = Vec::<OsString>::new();
        while let Some(parent) = ancestor.parent() {
            if let Some(name) = ancestor.file_name() {
                suffix.push(name.to_os_string());
            }
            if let Ok(mut canonical) = parent.canonicalize() {
                for component in suffix.iter().rev() {
                    canonical.push(component);
                }
                return Ok(Self(canonical));
            }
            ancestor = parent;
        }
        Ok(Self(resolved))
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

        let root = PathIdentity::resolve(root);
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

    pub fn into_path_buf(self) -> PathBuf {
        self.0.into_path_buf()
    }
}

impl AsRef<Path> for ScopedPath {
    fn as_ref(&self) -> &Path {
        self.as_path()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ScopedPathError {
    ParentTraversal,
    OutsideRoot,
    TooManySymlinks,
}

impl std::fmt::Display for ScopedPathError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ParentTraversal => formatter.write_str("path contains parent traversal"),
            Self::OutsideRoot => formatter.write_str("path is outside root"),
            Self::TooManySymlinks => formatter.write_str("too many symbolic link levels"),
        }
    }
}

impl std::error::Error for ScopedPathError {}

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
            ),
            "vmux-ai/vmux-cloud/.worktrees/one"
        );
        assert_eq!(
            DisplayPath::project_with_home(
                Path::new("/Users/me/.vmux/projects/gitlab.com/team/project"),
                Some(home),
            ),
            "gitlab.com/team/project"
        );
        assert_eq!(
            DisplayPath::project_with_home(Path::new("/Users/me/Projects/local"), Some(home)),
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
}
