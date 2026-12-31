use std::path::Path;

#[vmux_api::contract(Default, Eq)]
pub struct ProjectRow {
    pub path: String,
    #[serde(default)]
    pub identity: String,
    pub label: String,
    pub display_path: String,
    pub depth: u32,
    pub is_active: bool,
    pub is_worktree: bool,
    pub missing: bool,
    pub branch: String,
    #[serde(default)]
    pub kind: ProjectRowKind,
    #[serde(default)]
    pub expanded: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct ProjectDirectoryMatch<'a>(pub &'a [ProjectRow], pub &'a str);

impl<'a> From<ProjectDirectoryMatch<'a>> for Option<&'a ProjectRow> {
    fn from(input: ProjectDirectoryMatch<'a>) -> Self {
        let ProjectDirectoryMatch(projects, directory) = input;
        if directory.is_empty() {
            return None;
        }
        let directory = Path::new(directory);
        let mut selected: Option<&'a ProjectRow> = None;
        for project in projects {
            if project.depth != 0
                || project.path.is_empty()
                || !directory.starts_with(&project.path)
            {
                continue;
            }
            if selected.is_none_or(|current| project.path.len() > current.path.len()) {
                selected = Some(project);
            }
        }
        selected
    }
}

impl<'a> From<&'a ProjectRow> for &'a str {
    fn from(row: &'a ProjectRow) -> Self {
        if row.identity.is_empty() {
            &row.path
        } else {
            &row.identity
        }
    }
}

impl AsRef<str> for ProjectRow {
    fn as_ref(&self) -> &str {
        <&str>::from(self)
    }
}

#[vmux_api::contract(Copy, Default, Eq)]
pub enum ProjectRowKind {
    #[default]
    Project,
    Directory,
    File,
}

#[vmux_api::contract(Default, Eq)]
pub struct ProjectBranch {
    pub branch: String,
    pub checkout: String,
    pub label: String,
    pub insertions: u32,
    pub deletions: u32,
}

#[cfg(test)]
mod tests {
    use rkyv::rancor;

    use super::*;

    #[test]
    fn project_row_rkyv_roundtrip() {
        let row = ProjectRow {
            path: "/tmp/repo".to_string(),
            identity: "repo-1".to_string(),
            label: "repo".to_string(),
            display_path: "~/repo".to_string(),
            depth: 0,
            is_active: true,
            is_worktree: false,
            missing: false,
            branch: "main".to_string(),
            kind: ProjectRowKind::Project,
            expanded: true,
        };
        let bytes = rkyv::to_bytes::<rancor::Error>(&row).expect("serialize");
        let recovered = rkyv::from_bytes::<ProjectRow, rancor::Error>(&bytes).expect("deserialize");
        assert_eq!(row, recovered);
    }

    #[test]
    fn for_directory_picks_deepest_matching_root_project() {
        let projects = vec![
            ProjectRow {
                path: "/tmp".to_string(),
                depth: 0,
                ..Default::default()
            },
            ProjectRow {
                path: "/tmp/repo".to_string(),
                depth: 0,
                ..Default::default()
            },
            ProjectRow {
                path: "/tmp/repo/nested".to_string(),
                depth: 1,
                ..Default::default()
            },
        ];
        let matched = Option::<&ProjectRow>::from(ProjectDirectoryMatch(
            projects.as_slice(),
            "/tmp/repo/nested/src",
        ))
        .unwrap();
        assert_eq!(matched.path, "/tmp/repo");
    }
}
