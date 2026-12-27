use std::ffi::OsStr;
use std::fs::OpenOptions;
use std::io::Read;
use std::path::{Path, PathBuf};

use crate::platform::RegularOpenFlagsApplied;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitCheckoutRoot(PathBuf);

impl GitCheckoutRoot {
    const MAX_POINTER_BYTES: u64 = 64 * 1024;
    const MAX_CONFIG_BYTES: u64 = 1024 * 1024;

    pub fn primary_for_checkout(checkout: &Path) -> PathBuf {
        Self::resolve(checkout).0
    }

    fn resolve(checkout: &Path) -> Self {
        let dot_git = checkout.join(".git");
        let Some(text) = Self::read_bounded_regular_file(&dot_git, Self::MAX_POINTER_BYTES) else {
            return Self(checkout.to_path_buf());
        };
        let Some(gitdir) = text.trim().strip_prefix("gitdir:").map(str::trim) else {
            return Self(checkout.to_path_buf());
        };
        let gitdir = Self::resolve_relative(checkout, gitdir);
        let Ok(gitdir) = std::fs::canonicalize(&gitdir) else {
            return Self(checkout.to_path_buf());
        };
        let commondir_file = gitdir.join("commondir");
        let Some(commondir) =
            Self::read_bounded_regular_file(&commondir_file, Self::MAX_POINTER_BYTES)
        else {
            return Self(checkout.to_path_buf());
        };
        let common = Self::resolve_relative(&gitdir, commondir.trim());
        let Ok(common) = std::fs::canonicalize(&common) else {
            return Self(checkout.to_path_buf());
        };
        Self(
            WorktreeCommonDir(&common)
                .primary()
                .unwrap_or_else(|| checkout.to_path_buf()),
        )
    }

    fn resolve_relative(base: &Path, target: &str) -> PathBuf {
        let path = Path::new(target);
        if path.is_absolute() {
            path.to_path_buf()
        } else {
            base.join(path)
        }
    }

    fn read_bounded_regular_file(path: &Path, max_bytes: u64) -> Option<String> {
        let metadata = std::fs::symlink_metadata(path).ok()?;
        if metadata.file_type().is_symlink()
            || !metadata.file_type().is_file()
            || metadata.len() > max_bytes
        {
            return None;
        }
        let mut options = OpenOptions::new();
        options.read(true);
        let _ = RegularOpenFlagsApplied::from((&mut options, false));
        let file = options.open(path).ok()?;
        let opened = file.metadata().ok()?;
        if !opened.file_type().is_file() || opened.len() > max_bytes {
            return None;
        }
        let mut bytes = Vec::with_capacity(opened.len().min(max_bytes) as usize);
        file.take(max_bytes + 1).read_to_end(&mut bytes).ok()?;
        if bytes.len() as u64 > max_bytes {
            return None;
        }
        String::from_utf8(bytes).ok()
    }

    fn canonical_non_symlink_dir(path: &Path) -> Option<PathBuf> {
        let metadata = std::fs::symlink_metadata(path).ok()?;
        if metadata.is_dir() && !metadata.file_type().is_symlink() {
            std::fs::canonicalize(path).ok()
        } else {
            None
        }
    }
}

struct WorktreeCommonDir<'a>(&'a Path);

impl WorktreeCommonDir<'_> {
    fn primary(&self) -> Option<PathBuf> {
        if self.0.file_name() == Some(OsStr::new(".git")) {
            let parent = self.0.parent()?;
            return GitCheckoutRoot::canonical_non_symlink_dir(parent);
        }
        for name in ["config.worktree", "config"] {
            let Some(text) = GitCheckoutRoot::read_bounded_regular_file(
                &self.0.join(name),
                GitCheckoutRoot::MAX_CONFIG_BYTES,
            ) else {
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
                let candidate = GitCheckoutRoot::resolve_relative(self.0, value);
                if let Some(canonical) = GitCheckoutRoot::canonical_non_symlink_dir(&candidate) {
                    return Some(canonical);
                }
            }
        }
        None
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

    #[cfg(unix)]
    #[test]
    fn skips_fifo_and_symlink_config_worktree_without_blocking() {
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
        let fifo = common.join("config.worktree");
        let c_fifo = std::ffi::CString::new(fifo.to_str().unwrap()).unwrap();
        assert_eq!(unsafe { libc::mkfifo(c_fifo.as_ptr(), 0o600) }, 0);
        let real_config = dir.path().join("real-config");
        std::fs::write(
            &real_config,
            format!("[core]\n\tworktree = \"{}\"\n", primary.display()),
        )
        .unwrap();
        std::os::unix::fs::symlink(&real_config, common.join("config")).unwrap();

        assert_eq!(GitCheckoutRoot::primary_for_checkout(&worktree), worktree);
    }
}
