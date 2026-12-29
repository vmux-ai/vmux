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

impl ProjectRow {
    pub fn for_directory<'a>(projects: &'a [Self], directory: &str) -> Option<&'a Self> {
        if directory.is_empty() {
            return None;
        }
        let directory = Path::new(directory);
        let mut selected: Option<&Self> = None;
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

    pub fn identity_seed(&self) -> &str {
        if self.identity.is_empty() {
            &self.path
        } else {
            &self.identity
        }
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
        let matched = ProjectRow::for_directory(&projects, "/tmp/repo/nested/src").unwrap();
        assert_eq!(matched.path, "/tmp/repo");
    }
}
