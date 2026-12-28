use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::task::Waker;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_tasks::{IoTaskPool, Task};
use vmux_ecs::{OperationTarget, OperationTargetRevision};
use vmux_git::RepositoryProvisionOperation;
use vmux_git::worktree::RepoLabel;
use vmux_project::contract::{ProjectCatalogView, ProjectUiState, ProjectView};
use vmux_project::{ProjectId, ProjectRoute};

use super::{PendingProjectOperation, ProjectPageCatalog};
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
                let branch = RepoLabel::read(&directory)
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

#[derive(SystemParam)]
pub(super) struct ProjectOperationPages<'w, 's> {
    pages: Query<
        'w,
        's,
        (
            &'static vmux_ecs::PageMetadata,
            &'static ProjectPageRevision,
        ),
    >,
    pending: Query<'w, 's, &'static OperationTarget, With<PendingProjectOperation>>,
    catalogs: Query<'w, 's, &'static ProjectPageCatalog>,
    hierarchy: vmux_contract::layout::space::SpaceHierarchy<'w, 's>,
    collection_views:
        Query<'w, 's, &'static vmux_ecs::CollectionView, With<vmux_contract::layout::space::Space>>,
}

impl ProjectOperationPages<'_, '_> {
    pub(super) fn for_page(
        &self,
        webview: Entity,
        root: &Path,
    ) -> Option<(
        PendingProjectOperation,
        OperationTarget,
        OperationTargetRevision,
    )> {
        if self
            .pending
            .iter()
            .any(|operation| operation.entity() == webview)
        {
            return None;
        }
        let Ok((page, revision)) = self.pages.get(webview) else {
            return None;
        };
        if !ProjectRoute(&page.url).is_root() {
            return None;
        }
        Some((
            PendingProjectOperation {
                root: root.to_path_buf(),
            },
            OperationTarget::new(webview),
            OperationTargetRevision(revision.value),
        ))
    }

    pub(super) fn pending_state(&self, webview: Entity) -> ProjectUiState {
        let collection_view = self
            .hierarchy
            .get(webview)
            .and_then(|space| self.collection_views.get(space).ok())
            .copied()
            .unwrap_or_default();
        match self.catalogs.get(webview) {
            Ok(catalog) => ProjectUiState {
                view: ProjectView::Catalog(ProjectCatalogView {
                    entries: catalog.entries.clone(),
                    operation_pending: true,
                }),
                collection_view,
            },
            Err(_) => ProjectUiState {
                view: ProjectView::Loading,
                collection_view,
            },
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

pub(in crate::host) struct ProjectName(String);

impl ProjectName {
    pub(in crate::host) fn parse(value: &str) -> Result<Self, String> {
        let value = value.trim();
        if value.is_empty() || value == "." || value == ".." || value.contains(['/', '\\']) {
            return Err(vmux_i18n::translate("project-name-invalid"));
        }
        Ok(Self(value.to_string()))
    }

    pub(in crate::host) fn provision(
        self,
        root: &Path,
    ) -> Result<RepositoryProvisionOperation, String> {
        let destination = root.join(&self.0);
        if destination.exists() {
            return Err(vmux_i18n::translate("project-already-exists"));
        }
        Ok(RepositoryProvisionOperation::Initialize {
            destination,
            initial_branch: "main".to_string(),
        })
    }
}

pub(super) struct ProjectDeletion {
    path: PathBuf,
    imported: bool,
}

impl ProjectDeletion {
    pub(super) fn resolve(root: &Path, url: &str) -> Result<Self, String> {
        let root = root.canonicalize().map_err(|error| error.to_string())?;
        let path = ProjectRoute(url)
            .route_path(&root)
            .ok_or_else(|| vmux_i18n::translate("error-page-not-found"))??;
        if path == root {
            return Err(vmux_i18n::translate("error-page-not-found"));
        }
        ProjectRoute(url)
            .resolve(&root)
            .ok_or_else(|| vmux_i18n::translate("error-page-not-found"))??;
        let imported = path.parent() == Some(root.join("imported").as_path())
            && ExplorerStorage(&path)
                .symlink_metadata()
                .is_ok_and(|metadata| metadata.is_symlink());
        if !imported && !path.starts_with(&root) {
            return Err(vmux_i18n::translate("error-page-not-found"));
        }
        Ok(Self { path, imported })
    }

    pub(super) fn remove(self) -> Result<(), String> {
        if self.imported {
            ExplorerStorage(&self.path)
                .remove_file()
                .map_err(|error| error.to_string())
        } else {
            ExplorerStorage(&self.path)
                .remove_dir_all()
                .map_err(|error| error.to_string())
        }
    }
}

pub(in crate::host) struct GitHubRepository {
    pub(super) owner: String,
    pub(super) name: String,
    pub(super) remote: String,
}

impl GitHubRepository {
    pub(in crate::host) fn parse(value: &str) -> Result<Self, String> {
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
        if segments.next().is_some() || !Self::valid_segment(owner) || !Self::valid_segment(name) {
            return Err(vmux_i18n::translate("project-clone-invalid"));
        }
        let remote = format!("https://github.com/{owner}/{name}.git");
        Ok(Self {
            owner: owner.to_string(),
            name: name.to_string(),
            remote,
        })
    }

    fn valid_segment(value: &str) -> bool {
        !value.is_empty()
            && value != "."
            && value != ".."
            && value
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.'))
    }

    pub(in crate::host) fn destination(&self, root: &Path) -> PathBuf {
        root.join("github.com").join(&self.owner).join(&self.name)
    }

    pub(in crate::host) fn remote(&self) -> &str {
        &self.remote
    }

    pub(in crate::host) fn provision(
        self,
        root: &Path,
    ) -> Result<RepositoryProvisionOperation, String> {
        let destination = self.destination(root);
        if !vmux_path::PathIdentity::resolve(&destination)
            .as_path()
            .starts_with(vmux_path::PathIdentity::resolve(root).as_path())
        {
            return Err(vmux_i18n::translate("project-clone-invalid"));
        }
        if destination.exists() {
            return Err(vmux_i18n::translate("project-already-exists"));
        }
        Ok(RepositoryProvisionOperation::Clone {
            remote: self.remote,
            destination,
        })
    }
}
