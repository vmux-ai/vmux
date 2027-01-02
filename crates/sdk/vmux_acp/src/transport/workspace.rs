use std::path::{Path, PathBuf};

use vmux_path::BoundedRegular;

const MAX_GIT_POINTER_BYTES: u64 = 64 * 1024;

pub(crate) struct WorkspaceProbe<'a>(pub(crate) &'a Path);

impl From<WorkspaceProbe<'_>> for Option<PathBuf> {
    fn from(probe: WorkspaceProbe<'_>) -> Self {
        for ancestor in probe.0.ancestors() {
            let marker = ancestor.join(".git");
            let Ok(meta) = marker.symlink_metadata() else {
                continue;
            };
            if meta.is_dir() {
                return marker.canonicalize().ok();
            }
            if !meta.is_file() {
                return None;
            }
            let raw =
                String::try_from(BoundedRegular(marker.as_ref(), MAX_GIT_POINTER_BYTES)).ok()?;
            let gitdir = raw.trim().strip_prefix("gitdir:")?.trim();
            let candidate = Path::new(gitdir);
            let resolved = if candidate.is_absolute() {
                candidate.to_path_buf()
            } else {
                ancestor.join(candidate)
            }
            .canonicalize()
            .ok()?;
            let commondir_file = resolved.join("commondir");
            if let Ok(common_raw) = String::try_from(BoundedRegular(
                commondir_file.as_ref(),
                MAX_GIT_POINTER_BYTES,
            )) {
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
}

pub(crate) struct WorktreeVerifier<'a> {
    pub(crate) target: &'a Path,
    pub(crate) current_common: &'a Path,
}

impl From<WorktreeVerifier<'_>> for bool {
    fn from(verifier: WorktreeVerifier<'_>) -> Self {
        let worktrees_dir = verifier.current_common.join("worktrees");
        for ancestor in verifier.target.ancestors() {
            let marker = ancestor.join(".git");
            let Ok(meta) = marker.symlink_metadata() else {
                continue;
            };
            if meta.is_dir() {
                return marker.canonicalize().ok().as_deref() == Some(verifier.current_common);
            }
            if !meta.is_file() {
                return false;
            }
            let Ok(raw) = String::try_from(BoundedRegular(marker.as_ref(), MAX_GIT_POINTER_BYTES))
            else {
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
            let Ok(common_raw) = String::try_from(BoundedRegular(
                commondir_file.as_ref(),
                MAX_GIT_POINTER_BYTES,
            )) else {
                return false;
            };
            let common_candidate = Path::new(common_raw.trim());
            let common_path = if common_candidate.is_absolute() {
                common_candidate.to_path_buf()
            } else {
                resolved_gitdir.join(common_candidate)
            };
            if common_path.canonicalize().ok().as_deref() != Some(verifier.current_common) {
                return false;
            }
            let back_pointer = resolved_gitdir.join("gitdir");
            let Ok(back_raw) =
                String::try_from(BoundedRegular(back_pointer.as_ref(), MAX_GIT_POINTER_BYTES))
            else {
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
