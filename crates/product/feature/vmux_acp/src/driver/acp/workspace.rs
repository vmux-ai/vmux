use std::path::{Path, PathBuf};

pub(crate) struct WorkspaceFs;

impl WorkspaceFs {
    pub(crate) fn git_common_dir(start: &Path) -> Option<PathBuf> {
        for ancestor in start.ancestors() {
            let marker = ancestor.join(".git");
            let Ok(meta) = std::fs::symlink_metadata(&marker) else {
                continue;
            };
            if meta.is_dir() {
                return marker.canonicalize().ok();
            }
            if !meta.is_file() {
                return None;
            }
            let raw = std::fs::read_to_string(&marker).ok()?;
            let gitdir = raw.trim().strip_prefix("gitdir:")?.trim();
            let resolved = {
                let candidate = Path::new(gitdir);
                if candidate.is_absolute() {
                    candidate.to_path_buf()
                } else {
                    ancestor.join(candidate)
                }
            }
            .canonicalize()
            .ok()?;
            let commondir_file = resolved.join("commondir");
            if std::fs::symlink_metadata(&commondir_file).is_ok_and(|m| m.is_file())
                && let Ok(common_raw) = std::fs::read_to_string(&commondir_file)
            {
                let common = common_raw.trim();
                let candidate = Path::new(common);
                let path = if candidate.is_absolute() {
                    candidate.to_path_buf()
                } else {
                    resolved.join(candidate)
                };
                return path.canonicalize().ok();
            }
            return Some(resolved);
        }
        None
    }

    pub(crate) fn is_verified_worktree(target: &Path, current_common: &Path) -> bool {
        let worktrees_dir = current_common.join("worktrees");
        for ancestor in target.ancestors() {
            let marker = ancestor.join(".git");
            let Ok(meta) = std::fs::symlink_metadata(&marker) else {
                continue;
            };
            if meta.is_dir() {
                return marker.canonicalize().ok().as_deref() == Some(current_common);
            }
            if !meta.is_file() {
                return false;
            }
            let Ok(raw) = std::fs::read_to_string(&marker) else {
                return false;
            };
            let Some(gitdir) = raw.trim().strip_prefix("gitdir:").map(str::trim) else {
                return false;
            };
            let candidate = Path::new(gitdir);
            let resolved_gitdir = if candidate.is_absolute() {
                candidate.to_path_buf()
            } else {
                ancestor.join(candidate)
            };
            let Ok(resolved_gitdir) = resolved_gitdir.canonicalize() else {
                return false;
            };
            if !resolved_gitdir.starts_with(&worktrees_dir) {
                return false;
            }
            let commondir_file = resolved_gitdir.join("commondir");
            if !std::fs::symlink_metadata(&commondir_file).is_ok_and(|m| m.is_file()) {
                return false;
            }
            let Ok(common_raw) = std::fs::read_to_string(&commondir_file) else {
                return false;
            };
            let common_candidate = Path::new(common_raw.trim());
            let common_path = if common_candidate.is_absolute() {
                common_candidate.to_path_buf()
            } else {
                resolved_gitdir.join(common_candidate)
            };
            if common_path.canonicalize().ok().as_deref() != Some(current_common) {
                return false;
            }
            let back_pointer = resolved_gitdir.join("gitdir");
            if !std::fs::symlink_metadata(&back_pointer).is_ok_and(|m| m.is_file()) {
                return false;
            }
            let Ok(back_raw) = std::fs::read_to_string(&back_pointer) else {
                return false;
            };
            let back_candidate = Path::new(back_raw.trim());
            let back_path = if back_candidate.is_absolute() {
                back_candidate.to_path_buf()
            } else {
                resolved_gitdir.join(back_candidate)
            };
            return back_path.canonicalize().ok() == marker.canonicalize().ok();
        }
        false
    }
}
