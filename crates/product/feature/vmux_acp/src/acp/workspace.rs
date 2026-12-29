use std::path::{Path, PathBuf};

use super::transport::workspace::{WorkspaceProbe, WorktreeVerifier};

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
            working_directory: PathBuf::try_from(DirectoryPath {
                path: working_directory.into(),
                role: "working",
            })?,
            project_directory: PathBuf::try_from(DirectoryPath {
                path: project_directory.into(),
                role: "project",
            })?,
        })
    }

    pub(crate) fn allowed_from(&self, current_cwd: &Path) -> bool {
        let Ok(current) = current_cwd.canonicalize() else {
            return false;
        };
        if self.working_directory.starts_with(&current) {
            return true;
        }
        let Some(current_common) = Option::<PathBuf>::from(WorkspaceProbe(&current)) else {
            return false;
        };
        bool::from(WorktreeVerifier {
            target: &self.working_directory,
            current_common: &current_common,
        })
    }
}

struct DirectoryPath<'a> {
    path: PathBuf,
    role: &'a str,
}

impl TryFrom<DirectoryPath<'_>> for PathBuf {
    type Error = String;

    fn try_from(input: DirectoryPath<'_>) -> Result<Self, Self::Error> {
        if !input.path.is_absolute() {
            return Err(format!("{} path is not absolute", input.role));
        }
        let path = input
            .path
            .canonicalize()
            .map_err(|error| format!("invalid {} directory: {error}", input.role))?;
        if !path.is_dir() {
            return Err(format!("{} path is not a directory", input.role));
        }
        Ok(path)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;

    use super::*;

    #[test]
    fn resolves_existing_directories() {
        let project = tempfile::tempdir().unwrap();
        let working = project.path().join("working");
        fs::create_dir(&working).unwrap();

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
