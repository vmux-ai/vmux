use std::collections::HashMap;
use std::fs::Metadata;
use std::path::{Path, PathBuf};
use std::task::Waker;

use bevy_ecs::prelude::*;
use bevy_tasks::{IoTaskPool, Task};
use vmux_git::RepositoryProvisionOperation;
use vmux_git::worktree::RepoLabel;
use vmux_project::{ProjectId, ProjectRoute, ResolvedRoute, RoutePath};

use crate::host::project_store::{ProjectSaved, Snapshot};
use crate::storage::ExplorerStorage;

#[derive(Component)]
pub(super) struct ProjectCatalogTask {
    pub(super) revision: u64,
    pub(super) task: Task<HashMap<PathBuf, String>>,
}

impl From<(PathBuf, u64, Option<Waker>, Snapshot)> for ProjectCatalogTask {
    fn from(
        (_root, revision, wake, registrations): (PathBuf, u64, Option<Waker>, Snapshot),
    ) -> Self {
        let mut directories = Vec::new();
        for record in registrations.projects.values() {
            directories.push(record.directory.clone());
        }
        let task = IoTaskPool::get().spawn(async move {
            let mut branches = HashMap::new();
            for directory in directories {
                let branch = RepoLabel::try_from(directory.as_path())
                    .ok()
                    .map(|label| label.branch)
                    .unwrap_or_default();
                branches.insert(directory, branch);
            }
            if let Some(wake) = wake {
                wake.wake();
            }
            branches
        });
        Self { revision, task }
    }
}

#[derive(Component, Clone, Default, PartialEq, Eq)]
pub(super) struct ProjectPageRevision {
    pub(super) url: String,
    pub(super) value: u64,
}

impl From<&str> for ProjectPageRevision {
    fn from(url: &str) -> Self {
        Self {
            url: url.to_string(),
            value: 1,
        }
    }
}

#[derive(Component)]
pub(super) struct PendingSource(pub(super) ProjectSaved);

impl From<(&Path, &Path, Option<String>)> for PendingSource {
    fn from((root, directory, repository): (&Path, &Path, Option<String>)) -> Self {
        Self(ProjectSaved {
            root: root.to_path_buf(),
            id: ProjectId(format!("{}{}", crate::PROJECTS_ROOT, uuid::Uuid::new_v4())),
            directory: directory.to_path_buf(),
            name: directory
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            repository,
            revision: 0,
        })
    }
}

impl From<(&Path, &RepositoryProvisionOperation)> for PendingSource {
    fn from((root, operation): (&Path, &RepositoryProvisionOperation)) -> Self {
        match operation {
            RepositoryProvisionOperation::Initialize { destination, .. } => {
                Self::from((root, destination.as_path(), None))
            }
            RepositoryProvisionOperation::Clone {
                destination,
                remote,
            } => Self::from((root, destination.as_path(), Some(remote.clone()))),
        }
    }
}

pub(in crate::host) struct ProjectName(pub(in crate::host) String);

impl TryFrom<&str> for ProjectName {
    type Error = String;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let value = value.trim();
        if value.is_empty() || value == "." || value == ".." || value.contains(['/', '\\']) {
            return Err(vmux_i18n::translate("project-name-invalid"));
        }
        Ok(Self(value.to_string()))
    }
}

pub(super) struct ProjectDeletion {
    pub(super) path: PathBuf,
    pub(super) imported: bool,
}

impl TryFrom<(&Path, &str)> for ProjectDeletion {
    type Error = String;

    fn try_from((root, url): (&Path, &str)) -> Result<Self, Self::Error> {
        let root = root.canonicalize().map_err(|error| error.to_string())?;
        let path = RoutePath::from((ProjectRoute(url), root.as_path()))
            .0
            .ok_or_else(|| vmux_i18n::translate("error-page-not-found"))??;
        if path == root {
            return Err(vmux_i18n::translate("error-page-not-found"));
        }
        ResolvedRoute::try_from((ProjectRoute(url), root.as_path()))?
            .0
            .ok_or_else(|| vmux_i18n::translate("error-page-not-found"))?;
        let imported = path.parent() == Some(root.join("imported").as_path())
            && Metadata::try_from(ExplorerStorage(&path))
                .is_ok_and(|metadata| metadata.is_symlink());
        if !imported && !path.starts_with(&root) {
            return Err(vmux_i18n::translate("error-page-not-found"));
        }
        Ok(Self { path, imported })
    }
}

pub(in crate::host) struct GitHubRepository {
    pub(in crate::host) owner: String,
    pub(in crate::host) name: String,
    pub(in crate::host) remote: String,
}

impl TryFrom<&str> for GitHubRepository {
    type Error = String;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        let input = value.trim().trim_end_matches('/');
        if input.starts_with("http://") {
            return Err(vmux_i18n::translate("project-clone-invalid"));
        }
        let path = if let Some(path) = input.strip_prefix("git@github.com:") {
            path
        } else if let Some(path) = input.strip_prefix("https://github.com/") {
            path
        } else {
            input
        };
        let path = path.trim_end_matches(".git");
        let mut segments = path.split('/');
        let Some(owner) = segments.next() else {
            return Err(vmux_i18n::translate("project-clone-invalid"));
        };
        let Some(name) = segments.next() else {
            return Err(vmux_i18n::translate("project-clone-invalid"));
        };
        if segments.next().is_some()
            || ![owner, name].into_iter().all(|segment| {
                !segment.is_empty()
                    && segment != "."
                    && segment != ".."
                    && segment.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.')
                    })
            })
        {
            return Err(vmux_i18n::translate("project-clone-invalid"));
        }
        let remote = format!("https://github.com/{owner}/{name}.git");
        Ok(Self {
            owner: owner.to_string(),
            name: name.to_string(),
            remote,
        })
    }
}
