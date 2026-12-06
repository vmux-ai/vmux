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
            if let Ok(common_raw) = std::fs::read_to_string(&commondir_file) {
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
