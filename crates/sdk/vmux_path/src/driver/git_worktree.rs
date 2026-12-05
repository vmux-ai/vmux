use std::ffi::OsStr;
use std::path::{Path, PathBuf};

pub struct GitCheckoutRoot;

impl GitCheckoutRoot {
    pub fn primary_for_checkout(checkout: &Path) -> PathBuf {
        let dot_git = checkout.join(".git");
        if !Self::is_regular_non_symlink_file(&dot_git) {
            return checkout.to_path_buf();
        }
        let Ok(text) = std::fs::read_to_string(&dot_git) else {
            return checkout.to_path_buf();
        };
        let Some(gitdir) = text.trim().strip_prefix("gitdir:").map(str::trim) else {
            return checkout.to_path_buf();
        };
        let gitdir = Self::resolve_relative(checkout, gitdir);
        let Ok(gitdir) = gitdir.canonicalize() else {
            return checkout.to_path_buf();
        };
        let commondir_file = gitdir.join("commondir");
        if !Self::is_regular_non_symlink_file(&commondir_file) {
            return checkout.to_path_buf();
        }
        let Ok(commondir) = std::fs::read_to_string(&commondir_file) else {
            return checkout.to_path_buf();
        };
        let common = Self::resolve_relative(&gitdir, commondir.trim());
        let Ok(common) = common.canonicalize() else {
            return checkout.to_path_buf();
        };
        Self::primary_from_common(&common).unwrap_or_else(|| checkout.to_path_buf())
    }

    fn resolve_relative(base: &Path, target: &str) -> PathBuf {
        let path = Path::new(target);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            base.join(path)
        }
    }

    fn primary_from_common(common: &Path) -> Option<PathBuf> {
        if common.file_name() == Some(OsStr::new(".git")) {
            let parent = common.parent()?;
            return Self::canonical_non_symlink_dir(parent);
        }
        for name in ["config.worktree", "config"] {
            let Ok(text) = std::fs::read_to_string(common.join(name)) else {
                continue;
            };
            let mut in_core = false;
            for line in text.lines() {
                let trimmed = line.trim();
                if trimmed.starts_with('[') && trimmed.ends_with(']') {
                    let section = trimmed[1..trimmed.len() - 1].trim();
                    in_core = section.eq_ignore_ascii_case("core");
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
                let candidate = Self::resolve_relative(common, value);
                if let Some(canonical) = Self::canonical_non_symlink_dir(&candidate) {
                    return Some(canonical);
                }
            }
        }
        None
    }

    fn is_regular_non_symlink_file(path: &Path) -> bool {
        std::fs::symlink_metadata(path)
            .is_ok_and(|metadata| metadata.is_file() && !metadata.file_type().is_symlink())
    }

    fn canonical_non_symlink_dir(path: &Path) -> Option<PathBuf> {
        let metadata = std::fs::symlink_metadata(path).ok()?;
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            path.canonicalize().ok()
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_linked_worktree_via_dot_git_and_commondir() {
        let dir = tempfile::tempdir().unwrap();
        let primary = dir.path().join("primary");
        let worktree = dir.path().join("worktree");
        let git_common = primary.join(".git");
        let git_worktree = git_common.join("worktrees/feat");
        std::fs::create_dir_all(&git_worktree).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", git_worktree.display()),
        )
        .unwrap();
        std::fs::write(git_worktree.join("commondir"), "../..\n").unwrap();

        assert_eq!(
            GitCheckoutRoot::primary_for_checkout(&worktree),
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
        std::fs::create_dir_all(&primary).unwrap();
        std::fs::create_dir_all(&git_worktree).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();
        std::fs::write(
            worktree.join(".git"),
            format!("gitdir: {}\n", git_worktree.display()),
        )
        .unwrap();
        std::fs::write(git_worktree.join("commondir"), "../..\n").unwrap();
        std::fs::write(
            common.join("config.worktree"),
            format!("[core]\n\tworktree = \"{}\"\n", primary.display()),
        )
        .unwrap();

        assert_eq!(
            GitCheckoutRoot::primary_for_checkout(&worktree),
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
        std::fs::create_dir_all(&git_worktree).unwrap();
        std::fs::create_dir_all(&worktree).unwrap();
        let real_dot_git = dir.path().join("real-dot-git");
        std::fs::write(
            &real_dot_git,
            format!("gitdir: {}\n", git_worktree.display()),
        )
        .unwrap();
        std::os::unix::fs::symlink(&real_dot_git, worktree.join(".git")).unwrap();
        std::fs::write(git_worktree.join("commondir"), "../..\n").unwrap();

        assert_eq!(GitCheckoutRoot::primary_for_checkout(&worktree), worktree);
    }
}
