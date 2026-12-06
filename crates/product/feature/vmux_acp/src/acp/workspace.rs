use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct WorkspaceLocation {
    pub(crate) name: String,
    pub(crate) revision: String,
    pub(crate) working_directory: PathBuf,
    pub(crate) project_directory: PathBuf,
}

impl WorkspaceLocation {
    pub(crate) fn new(
        name: String,
        revision: String,
        working_directory: impl Into<PathBuf>,
        project_directory: impl Into<PathBuf>,
    ) -> Result<Self, String> {
        if name.trim().is_empty() {
            return Err("workspace name is empty".to_string());
        }
        if revision.trim().is_empty() {
            return Err("workspace revision is empty".to_string());
        }
        Ok(Self {
            name,
            revision,
            working_directory: Self::directory(working_directory.into(), "working")?,
            project_directory: Self::directory(project_directory.into(), "project")?,
        })
    }

    pub(crate) fn allowed_from(&self, current_cwd: &Path) -> bool {
        let Ok(current) = current_cwd.canonicalize() else {
            return false;
        };
        if self.working_directory.starts_with(&current) {
            return true;
        }
        match (
            Self::git_common_dir(&current),
            Self::git_common_dir(&self.working_directory),
        ) {
            (Some(current_common), Some(target_common)) => current_common == target_common,
            _ => false,
        }
    }

    fn git_common_dir(start: &Path) -> Option<PathBuf> {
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

    fn directory(path: PathBuf, role: &str) -> Result<PathBuf, String> {
        if !path.is_absolute() {
            return Err(format!("{role} path is not absolute"));
        }
        let path = path
            .canonicalize()
            .map_err(|error| format!("invalid {role} directory: {error}"))?;
        if !path.is_dir() {
            return Err(format!("{role} path is not a directory"));
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_existing_directories() {
        let project = tempfile::tempdir().unwrap();
        let working = project.path().join("working");
        std::fs::create_dir(&working).unwrap();

        let location = WorkspaceLocation::new(
            "workspace".to_string(),
            "feature/workspace".to_string(),
            &working,
            project.path(),
        )
        .unwrap();

        assert_eq!(location.working_directory, working.canonicalize().unwrap());
        assert_eq!(
            location.project_directory,
            project.path().canonicalize().unwrap()
        );
    }

    #[test]
    fn rejects_missing_directories() {
        let project = tempfile::tempdir().unwrap();

        assert!(
            WorkspaceLocation::new(
                "workspace".to_string(),
                "feature/workspace".to_string(),
                project.path().join("missing"),
                project.path(),
            )
            .is_err()
        );
    }
}
