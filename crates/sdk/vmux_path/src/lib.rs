use std::ops::Deref;
use std::path::{Component, Path, PathBuf};
use std::{env, fmt};

pub use file_url::{FileUrl, FileUrlLocation};
pub use navigation::{LoopbackHost, NavigationAnalysis, NavigationText};
pub use storage::atomic::{
    AtomicEncoded, AtomicFile, AtomicPublication, ParentDirEnsured, TempSequence,
};
pub use storage::bounded::{
    BlockingExclusiveFileLock, BoundedFile, BoundedRegular, BoundedSymlink, DirectorySynced,
    ExclusiveFileLock, FileLock, RegularFileSynced, SharedFileLock,
};
pub use storage::codec::FileCodecError;
pub use storage::executable::{Executable, ExecutableSearchPaths, SystemPathEnv};
pub use storage::fs::{
    AppendFile, CanonicalPath, CreatedNewFile, DirectoryEntries, DirectoryTreeCreated,
    DirectoryTreeRemoved, EntryMetadata, EntryRenamed, FileRemoved, LinkMetadata, ReadOnlyFile,
};
pub use storage::git_worktree::GitCheckoutRoot;
pub use storage::secure::{FileModeSet, PrivateCreateMode, PrivateDirEnsured, SecurePath};
pub use windows_path::{
    WindowsAbsolute, WindowsHomeEnv, WindowsPath, WindowsPathExt, WindowsPathKind,
    WindowsPathValidator,
};

use platform::HomeDir;
use storage::symlink::SymlinkResolver;

mod file_url;
mod navigation;
mod platform;
mod storage;
mod windows_path;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct UserHome(pub PathBuf);

impl TryFrom<()> for UserHome {
    type Error = ();

    fn try_from((): ()) -> Result<Self, Self::Error> {
        HomeDir::from(()).0.map(Self).ok_or(())
    }
}

impl AsRef<Path> for UserHome {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Deref for UserHome {
    type Target = PathBuf;

    fn deref(&self) -> &Self::Target {
        &self.0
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
pub struct DisplayPath(pub String);

impl From<&Path> for DisplayPath {
    fn from(path: &Path) -> Self {
        Self::from((path, HomeDir::from(()).0.as_deref()))
    }
}

impl From<&PathBuf> for DisplayPath {
    fn from(path: &PathBuf) -> Self {
        Self::from(path.as_path())
    }
}

impl From<(&Path, Option<&Path>)> for DisplayPath {
    fn from((path, home): (&Path, Option<&Path>)) -> Self {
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

impl fmt::Display for DisplayPath {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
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
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LexicalPath<'a>(pub &'a Path);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PathIdentity(pub PathBuf);

impl From<LexicalPath<'_>> for PathIdentity {
    fn from(LexicalPath(path): LexicalPath<'_>) -> Self {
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
        Self(normalized)
    }
}

impl From<LexicalPath<'_>> for PathBuf {
    fn from(path: LexicalPath<'_>) -> Self {
        PathIdentity::from(path).0
    }
}

impl From<&Path> for PathIdentity {
    fn from(path: &Path) -> Self {
        let anchored = if path.is_absolute() {
            path.to_path_buf()
        } else if let Ok(cwd) = env::current_dir() {
            cwd.join(path)
        } else {
            path.to_path_buf()
        };
        if let Ok(canonical) = anchored.canonicalize() {
            return Self(canonical);
        }
        if let Some(resolved) = Option::<PathBuf>::from(SymlinkResolver(&anchored)) {
            return Self(resolved);
        }
        let normalized = Self::from(LexicalPath(&anchored)).0;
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
}

impl From<PathBuf> for PathIdentity {
    fn from(path: PathBuf) -> Self {
        Self::from(path.as_path())
    }
}

impl From<&PathBuf> for PathIdentity {
    fn from(path: &PathBuf) -> Self {
        Self::from(path.as_path())
    }
}

impl From<&str> for PathIdentity {
    fn from(path: &str) -> Self {
        Self::from(Path::new(path))
    }
}

impl From<&String> for PathIdentity {
    fn from(path: &String) -> Self {
        Self::from(Path::new(path.as_str()))
    }
}

impl From<String> for PathIdentity {
    fn from(path: String) -> Self {
        Self::from(Path::new(&path))
    }
}

impl AsRef<Path> for PathIdentity {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Deref for PathIdentity {
    type Target = PathBuf;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl From<PathIdentity> for PathBuf {
    fn from(identity: PathIdentity) -> Self {
        identity.0
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ScopedPath(pub PathIdentity);

impl TryFrom<(&Path, &Path)> for ScopedPath {
    type Error = ScopedPathError;

    fn try_from((raw_root, path): (&Path, &Path)) -> Result<Self, Self::Error> {
        if path
            .components()
            .any(|component| component == Component::ParentDir)
        {
            return Err(ScopedPathError::ParentTraversal);
        }

        if raw_root.as_os_str().is_empty() {
            return Err(ScopedPathError::OutsideRoot);
        }
        let root = Option::<PathBuf>::from(SymlinkResolver(raw_root))
            .map(PathIdentity)
            .ok_or(ScopedPathError::TooManySymlinks)?;
        if root.0.as_os_str().is_empty() || !root.0.is_absolute() {
            return Err(ScopedPathError::OutsideRoot);
        }
        let joined = (!path.is_absolute()).then(|| root.0.join(path));
        let candidate_path = joined.as_deref().unwrap_or(path);
        let candidate = Option::<PathBuf>::from(SymlinkResolver(candidate_path))
            .map(PathIdentity)
            .ok_or(ScopedPathError::TooManySymlinks)?;
        if !candidate.0.starts_with(&root.0) {
            return Err(ScopedPathError::OutsideRoot);
        }
        Ok(Self(candidate))
    }
}

impl From<ScopedPath> for PathBuf {
    fn from(path: ScopedPath) -> Self {
        path.0.into()
    }
}

impl AsRef<Path> for ScopedPath {
    fn as_ref(&self) -> &Path {
        self.0.as_ref()
    }
}

impl Deref for ScopedPath {
    type Target = PathBuf;

    fn deref(&self) -> &Self::Target {
        &self.0.0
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

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::fs;
    #[cfg(unix)]
    use std::os::unix::fs::symlink;

    use super::*;

    #[test]
    fn missing_leaf_uses_canonical_parent() {
        let directory = env::current_dir().unwrap();
        let parent = directory.canonicalize().unwrap();

        assert_eq!(
            PathIdentity::from(directory.join("missing")).as_ref(),
            parent.join("missing")
        );
    }

    #[test]
    fn relative_parent_components_are_normalized() {
        assert_eq!(
            PathIdentity::from(LexicalPath(Path::new("a/b/../c"))).as_ref(),
            Path::new("a/c")
        );
        assert_eq!(
            PathIdentity::from(LexicalPath(Path::new("../../a"))).as_ref(),
            Path::new("../../a")
        );
    }

    #[test]
    fn project_display_paths_remove_managed_prefixes() {
        let home = Path::new("/Users/me");

        assert_eq!(
            DisplayPath::from((
                Path::new("/Users/me/.vmux/projects/github.com/vmux-ai/vmux-cloud/.worktrees/one"),
                Some(home),
            ))
            .as_ref(),
            "vmux-ai/vmux-cloud/.worktrees/one"
        );
        assert_eq!(
            DisplayPath::from((
                Path::new("/Users/me/.vmux/projects/gitlab.com/team/project"),
                Some(home),
            ))
            .as_ref(),
            "gitlab.com/team/project"
        );
        assert_eq!(
            DisplayPath::from((Path::new("/Users/me/Projects/local"), Some(home))).as_ref(),
            "~/Projects/local"
        );
    }

    #[test]
    fn scoped_path_accepts_relative_and_absolute_children() {
        let directory = tempfile::tempdir().unwrap();
        let child = directory.path().join("child");
        let expected = directory.path().canonicalize().unwrap().join("child");

        assert_eq!(
            ScopedPath::try_from((directory.path(), Path::new("child")))
                .unwrap()
                .as_ref(),
            expected
        );
        assert_eq!(
            ScopedPath::try_from((directory.path(), child.as_path()))
                .unwrap()
                .as_ref(),
            expected
        );
    }

    #[test]
    fn scoped_path_rejects_parent_traversal() {
        let directory = tempfile::tempdir().unwrap();

        assert_eq!(
            ScopedPath::try_from((directory.path(), Path::new("../outside"))),
            Err(ScopedPathError::ParentTraversal)
        );
    }

    #[cfg(unix)]
    #[test]
    fn scoped_path_rejects_symlink_escape_for_missing_leaf() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        symlink(outside.path(), root.path().join("escape")).unwrap();

        assert_eq!(
            ScopedPath::try_from((root.path(), Path::new("escape/missing"))),
            Err(ScopedPathError::OutsideRoot)
        );
    }

    #[cfg(unix)]
    #[test]
    fn scoped_path_rejects_dangling_symlink_escape() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let missing_target = outside.path().join("nonexistent-target");
        symlink(&missing_target, root.path().join("dangling")).unwrap();

        assert_eq!(
            ScopedPath::try_from((root.path(), Path::new("dangling"))),
            Err(ScopedPathError::OutsideRoot)
        );
        assert_eq!(
            ScopedPath::try_from((root.path(), Path::new("dangling/child"))),
            Err(ScopedPathError::OutsideRoot)
        );
    }

    #[cfg(unix)]
    #[test]
    fn scoped_path_rejects_symlink_parent_dir_escape() {
        let root = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        let outside_sub = outside.path().join("sub");
        fs::create_dir(&outside_sub).unwrap();
        symlink(&outside_sub, root.path().join("escape")).unwrap();
        symlink("escape/../secret", root.path().join("trick")).unwrap();
        symlink("escape/..", root.path().join("parent_link")).unwrap();

        assert_eq!(
            ScopedPath::try_from((root.path(), Path::new("trick"))),
            Err(ScopedPathError::OutsideRoot)
        );
        assert_eq!(
            ScopedPath::try_from((root.path(), Path::new("parent_link/secret"))),
            Err(ScopedPathError::OutsideRoot)
        );
    }

    #[cfg(unix)]
    #[test]
    fn scoped_path_rejects_symlink_loop_and_deep_chain() {
        let root = tempfile::tempdir().unwrap();
        symlink("loop_b", root.path().join("loop_a")).unwrap();
        symlink("loop_a", root.path().join("loop_b")).unwrap();

        assert_eq!(
            ScopedPath::try_from((root.path(), Path::new("loop_a"))),
            Err(ScopedPathError::TooManySymlinks)
        );
        assert_eq!(
            ScopedPath::try_from((root.path(), Path::new("loop_a/child"))),
            Err(ScopedPathError::TooManySymlinks)
        );

        let outside = tempfile::tempdir().unwrap();
        for index in 0..41 {
            let target = format!("hop_{}", index + 1);
            symlink(target, root.path().join(format!("hop_{index}"))).unwrap();
        }
        symlink(outside.path().join("secret"), root.path().join("hop_41")).unwrap();

        assert_eq!(
            ScopedPath::try_from((root.path(), Path::new("hop_0"))),
            Err(ScopedPathError::TooManySymlinks)
        );
    }

    #[test]
    fn scoped_path_rejects_empty_and_unresolved_relative_roots() {
        assert_eq!(
            ScopedPath::try_from((Path::new(""), Path::new("/etc/passwd"))),
            Err(ScopedPathError::OutsideRoot)
        );
        assert_eq!(
            ScopedPath::try_from((Path::new(""), Path::new("child"))),
            Err(ScopedPathError::OutsideRoot)
        );
        assert_eq!(
            ScopedPath::try_from((
                Path::new("nonexistent-relative-root-vmux"),
                Path::new("/etc/passwd"),
            )),
            Err(ScopedPathError::OutsideRoot)
        );
    }
}
