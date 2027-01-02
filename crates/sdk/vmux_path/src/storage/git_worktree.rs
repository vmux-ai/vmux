use std::ffi::OsStr;
use std::fs;
use std::path::{Path, PathBuf};

use crate::BoundedRegular;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitCheckoutRoot(pub PathBuf);

impl GitCheckoutRoot {
    const MAX_POINTER_BYTES: u64 = 64 * 1024;
    const MAX_CONFIG_BYTES: u64 = 1024 * 1024;
}

impl From<GitCheckoutRoot> for PathBuf {
    fn from(root: GitCheckoutRoot) -> Self {
        root.0
    }
}

impl From<&Path> for GitCheckoutRoot {
    fn from(checkout: &Path) -> Self {
        let dot_git = checkout.join(".git");
        let Ok(text) = String::try_from(BoundedRegular(dot_git.as_path(), Self::MAX_POINTER_BYTES))
        else {
            return Self(checkout.to_path_buf());
        };
        let Some(gitdir) = text.trim().strip_prefix("gitdir:").map(str::trim) else {
            return Self(checkout.to_path_buf());
        };
        let gitdir_path = Path::new(gitdir);
        let gitdir = if gitdir_path.is_absolute() {
            gitdir_path.to_path_buf()
        } else {
            checkout.join(gitdir_path)
        };
        let Ok(gitdir) = fs::canonicalize(&gitdir) else {
            return Self(checkout.to_path_buf());
        };
        let commondir_file = gitdir.join("commondir");
        let Ok(commondir) = String::try_from(BoundedRegular(
            commondir_file.as_path(),
            Self::MAX_POINTER_BYTES,
        )) else {
            return Self(checkout.to_path_buf());
        };
        let common_path = Path::new(commondir.trim());
        let common = if common_path.is_absolute() {
            common_path.to_path_buf()
        } else {
            gitdir.join(common_path)
        };
        let Ok(common) = fs::canonicalize(&common) else {
            return Self(checkout.to_path_buf());
        };
        Self(Option::from(WorktreeCommonDir(&common)).unwrap_or_else(|| checkout.to_path_buf()))
    }
}

struct CanonicalDir(Option<PathBuf>);

impl From<&Path> for CanonicalDir {
    fn from(path: &Path) -> Self {
        let canonical = fs::symlink_metadata(path)
            .ok()
            .filter(|metadata| metadata.is_dir() && !metadata.file_type().is_symlink())
            .and_then(|_| fs::canonicalize(path).ok());
        Self(canonical)
    }
}

struct WorktreeCommonDir<'a>(&'a Path);

impl From<WorktreeCommonDir<'_>> for Option<PathBuf> {
    fn from(common: WorktreeCommonDir<'_>) -> Self {
        if common.0.file_name() == Some(OsStr::new(".git")) {
            let parent = common.0.parent()?;
            return CanonicalDir::from(parent).0;
        }
        for name in ["config.worktree", "config"] {
            let candidate_config = common.0.join(name);
            let Ok(text) = String::try_from(BoundedRegular(
                candidate_config.as_path(),
                GitCheckoutRoot::MAX_CONFIG_BYTES,
            )) else {
                continue;
            };
            let mut in_core = false;
            for line in text.lines() {
                let trimmed = line.trim();
                if let Some(section) = trimmed.strip_prefix('[').and_then(|s| s.strip_suffix(']')) {
                    in_core = section.trim().eq_ignore_ascii_case("core");
                    continue;
                }
                if !in_core {
                    continue;
                }
                let Some((key, value)) = trimmed.split_once('=') else {
                    continue;
                };
                if !key.trim().eq_ignore_ascii_case("worktree") {
                    continue;
                }
                let value = value.trim().trim_matches('"');
                if value.is_empty() {
                    continue;
                }
                let target = Path::new(value);
                let candidate = if target.is_absolute() {
                    target.to_path_buf()
                } else {
                    common.0.join(target)
                };
                if let Some(canonical) = CanonicalDir::from(candidate.as_path()).0 {
                    return Some(canonical);
                }
            }
        }
        None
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
    fn resolves_linked_worktree_via_dot_git_and_commondir() {
        let dir = tempfile::tempdir().unwrap();
        let primary = dir.path().join("primary");
        let worktree = dir.path().join("worktree");
        let git_common = primary.join(".git");
        let git_worktree = git_common.join("worktrees/feat");
        fs::create_dir_all(&git_worktree).unwrap();
        fs::create_dir_all(&worktree).unwrap();
        fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", git_worktree.display()),
        )
        .unwrap();
        fs::write(git_worktree.join("commondir"), "../..\n").unwrap();

        assert_eq!(
            GitCheckoutRoot::from(worktree.as_path()).0,
            primary.canonicalize().unwrap()
        );
    }

    #[test]
    fn resolves_worktree_from_core_worktree_config() {
        let dir = tempfile::tempdir().unwrap();
        let primary = dir.path().join("primary");
        let common = dir.path().join("repo.git");
        let git_worktree = common.join("worktrees/feat");
        let worktree = dir.path().join("wt");
        fs::create_dir_all(&primary).unwrap();
        fs::create_dir_all(&git_worktree).unwrap();
        fs::create_dir_all(&worktree).unwrap();
        fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", git_worktree.display()),
        )
        .unwrap();
        fs::write(git_worktree.join("commondir"), "../..\n").unwrap();
        fs::write(
            common.join("config.worktree"),
            format!("[core]\n\tworktree = \"{}\"\n", primary.display()),
        )
        .unwrap();

        assert_eq!(
            GitCheckoutRoot::from(worktree.as_path()).0,
            primary.canonicalize().unwrap()
        );
    }

    #[cfg(unix)]
    #[test]
    fn rejects_symlinked_dot_git_and_commondir() {
        let dir = tempfile::tempdir().unwrap();
        let primary = dir.path().join("primary");
        let worktree = dir.path().join("worktree");
        let git_common = primary.join(".git");
        let git_worktree = git_common.join("worktrees/feat");
        fs::create_dir_all(&git_worktree).unwrap();
        fs::create_dir_all(&worktree).unwrap();
        let real_dot_git = dir.path().join("real-dot-git");
        fs::write(
            &real_dot_git,
            format!("gitdir: {}\n", git_worktree.display()),
        )
        .unwrap();
        symlink(&real_dot_git, worktree.join(".git")).unwrap();
        fs::write(git_worktree.join("commondir"), "../..\n").unwrap();

        assert_eq!(GitCheckoutRoot::from(worktree.as_path()).0, worktree);
    }

    #[cfg(unix)]
    #[test]
    fn skips_fifo_and_symlink_config_worktree_without_blocking() {
        let dir = tempfile::tempdir().unwrap();
        let primary = dir.path().join("primary");
        let common = dir.path().join("repo.git");
        let git_worktree = common.join("worktrees/feat");
        let worktree = dir.path().join("wt");
        fs::create_dir_all(&primary).unwrap();
        fs::create_dir_all(&git_worktree).unwrap();
        fs::create_dir_all(&worktree).unwrap();
        fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", git_worktree.display()),
        )
        .unwrap();
        fs::write(git_worktree.join("commondir"), "../..\n").unwrap();
        let fifo = common.join("config.worktree");
        let c_fifo = CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let real_config = dir.path().join("real-config");
        fs::write(
            &real_config,
            format!("[core]\n\tworktree = \"{}\"\n", primary.display()),
        )
        .unwrap();
        symlink(&real_config, common.join("config")).unwrap();

        assert_eq!(GitCheckoutRoot::from(worktree.as_path()).0, worktree);
    }
}
