use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use bevy_ecs::prelude::Component;

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct McpWorkspaceRoot {
    pub checkout_root: PathBuf,
    pub primary_root: PathBuf,
}

impl McpWorkspaceRoot {
    pub fn resolve(cwd: &Path) -> Option<Self> {
        let mut current = if cwd.is_file() { cwd.parent()? } else { cwd };
        loop {
            let dot_git = current.join(".git");
            if crate::driver::fs::LocalFs::symlink_metadata(&dot_git).is_ok() {
                let checkout_root = current
                    .canonicalize()
                    .unwrap_or_else(|_| current.to_path_buf());
                let primary_root = Self::primary_for_checkout(&checkout_root);
                return Some(Self {
                    checkout_root,
                    primary_root,
                });
            }
            if current.join(".vmux/mcp.ron").is_file()
                || current.join(".vmux/mcp.local.ron").is_file()
            {
                let checkout_root = current
                    .canonicalize()
                    .unwrap_or_else(|_| current.to_path_buf());
                return Some(Self {
                    primary_root: checkout_root.clone(),
                    checkout_root,
                });
            }
            current = current.parent()?;
        }
    }

    fn primary_for_checkout(checkout: &Path) -> PathBuf {
        let dot_git = checkout.join(".git");
        if !crate::driver::fs::LocalFs::is_regular_non_symlink_file(&dot_git) {
            return checkout.to_path_buf();
        }
        let Ok(text) = crate::driver::fs::LocalFs::read_to_string(&dot_git) else {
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
        if !crate::driver::fs::LocalFs::is_regular_non_symlink_file(&commondir_file) {
            return checkout.to_path_buf();
        }
        let Ok(commondir) = crate::driver::fs::LocalFs::read_to_string(&commondir_file) else {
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
            return crate::driver::fs::LocalFs::canonical_non_symlink_dir(parent);
        }
        for name in ["config.worktree", "config"] {
            let Ok(text) = crate::driver::fs::LocalFs::read_to_string(&common.join(name)) else {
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
                if let Some(canonical) =
                    crate::driver::fs::LocalFs::canonical_non_symlink_dir(&candidate)
                {
                    return Some(canonical);
                }
            }
        }
        None
    }
}
