use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::Task;
use vmux_contract::workspace::ProjectSessionActivity;
use vmux_ecs::UiEventPlugin;
use vmux_project::contract::{
    ProjectArchiveRequest, ProjectCatalogView, ProjectCloneRequest, ProjectCollectionViewRequest,
    ProjectCreateRequest, ProjectDeleteRequest, ProjectEntry, ProjectImportRequest, ProjectUiState,
    ProjectView,
};
use vmux_project::{AttachedProjectRoute, ProjectId, ProjectRoute, RoutePath};
use vmux_window::dialog::{NativeDialogPlugin, NativeDialogSet};

use super::project_form::ProjectFormPlugin;
use super::project_store::{
    ProjectErrorFormatter, ProjectSaved, ProjectStorePlugin, Snapshot, StoreSet,
};
pub(super) use model::{GitHubRepository, ProjectName};
use model::{PendingSource, ProjectCatalogTask, ProjectDeletion, ProjectPageRevision};

mod actions;
mod catalog;
mod context;
mod lifecycle;
mod model;
mod refresh;
#[cfg(test)]
mod tests;

pub(super) struct ProjectPagePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ProjectUpdateSet {
    Catalog,
    Operations,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ProjectPostSet {
    Operations,
    Catalog,
}

impl Plugin for ProjectPagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            NativeDialogPlugin,
            vmux_ecs::UiStatePlugin::<ProjectUiState>::default(),
            ProjectStorePlugin,
            ProjectFormPlugin,
        ))
        .add_message::<vmux_contract::NewTabRequest>()
        .add_message::<vmux_contract::OpenRequest>()
        .add_plugins((
            UiEventPlugin::<ProjectCreateRequest>::default(),
            UiEventPlugin::<ProjectImportRequest>::default(),
            UiEventPlugin::<ProjectCloneRequest>::default(),
            UiEventPlugin::<ProjectArchiveRequest>::default(),
            UiEventPlugin::<ProjectDeleteRequest>::default(),
            UiEventPlugin::<ProjectCollectionViewRequest>::default(),
        ))
        .configure_sets(
            Update,
            (ProjectUpdateSet::Catalog, ProjectUpdateSet::Operations)
                .chain()
                .after(NativeDialogSet::Collect)
                .after(StoreSet::Load)
                .after(StoreSet::Write),
        )
        .configure_sets(
            PostUpdate,
            (ProjectPostSet::Operations, ProjectPostSet::Catalog).chain(),
        )
        .add_plugins((
            actions::ActionsPlugin,
            catalog::CatalogPlugin,
            context::ContextPlugin,
            lifecycle::LifecyclePlugin,
            refresh::RefreshPlugin,
        ));
    }
}

#[derive(Component)]
struct Choices(Vec<ProjectEntry>);

impl From<&ProjectUiState> for Choices {
    fn from(state: &ProjectUiState) -> Self {
        Self(match &state.view {
            ProjectView::Catalog(catalog) => catalog.entries.clone(),
            ProjectView::Detail(detail) => detail.choices.clone(),
            ProjectView::Loading | ProjectView::Error(_) => Vec::new(),
        })
    }
}

#[derive(Component, Clone, Default)]
struct ProjectPageCatalog {
    entries: Vec<ProjectEntry>,
    operation_pending: bool,
}

impl From<(&Snapshot, &HashMap<PathBuf, String>)> for ProjectPageCatalog {
    fn from((registry, branches): (&Snapshot, &HashMap<PathBuf, String>)) -> Self {
        let mut entries = Vec::new();
        for (url, record) in &registry.projects {
            if registry.hidden.contains(url) {
                continue;
            }
            let source = record
                .repository
                .clone()
                .unwrap_or_else(|| vmux_path::DisplayPath::project(&record.directory));
            entries.push(ProjectEntry {
                id: ProjectId(url.clone()),
                url: url.clone(),
                name: record.name.clone(),
                path: record.directory.to_string_lossy().into_owned(),
                source,
                repository: record.repository.clone(),
                revision: record.revision,
                archived: registry.archived.contains(url),
                branch: branches.get(&record.directory).cloned().unwrap_or_default(),
                ..Default::default()
            });
        }
        entries.sort_by(|l, r| {
            l.name
                .to_lowercase()
                .cmp(&r.name.to_lowercase())
                .then_with(|| l.path.cmp(&r.path))
        });
        Self {
            entries,
            operation_pending: false,
        }
    }
}

impl<'a, I: IntoIterator<Item = &'a ProjectSessionActivity>> From<(ProjectPageCatalog, I)>
    for ProjectPageCatalog
{
    fn from((mut catalog, sessions): (ProjectPageCatalog, I)) -> Self {
        for entry in &mut catalog.entries {
            (entry.ongoing_sessions, entry.stale_sessions) = (0, 0);
        }
        for session in sessions {
            for entry in &mut catalog.entries {
                if session.cwd.starts_with(Path::new(&entry.path)) {
                    entry.stale_sessions += u32::from(session.stale);
                    entry.ongoing_sessions += u32::from(!session.stale && session.ongoing);
                }
            }
        }
        catalog
    }
}

impl From<ProjectPageCatalog> for ProjectUiState {
    fn from(catalog: ProjectPageCatalog) -> Self {
        Self {
            view: ProjectView::Catalog(ProjectCatalogView {
                entries: catalog.entries,
                operation_pending: catalog.operation_pending,
            }),
            ..Default::default()
        }
    }
}

#[derive(Component)]
struct PendingProjectOperation {
    root: PathBuf,
}

#[derive(Component)]
struct ImportDialog(Entity);

#[derive(Component)]
struct ProjectImportTask(Task<Result<Option<ProjectSaved>, String>>);

#[derive(Component)]
struct Registration;

#[derive(Component)]
struct ProjectDeleteTask(Task<Result<(), String>>);

#[derive(Component)]
struct Deletion;

#[derive(Component)]
struct DeletionOutcome(Result<(), String>);

pub(super) struct ProjectImport<'a> {
    pub(super) root: &'a Path,
    pub(super) selected: &'a Path,
}

impl TryFrom<ProjectImport<'_>> for ProjectSaved {
    type Error = String;

    fn try_from(import: ProjectImport<'_>) -> Result<Self, Self::Error> {
        let selected = import
            .selected
            .canonicalize()
            .map_err(|error| error.to_string())?;
        if !selected.join(".git").exists() {
            return Err(vmux_i18n::translate("project-import-not-repository"));
        }
        let url = AttachedProjectRoute::try_from(("vmux", import.root, selected.as_path()))
            .map(|route| route.0)
            .map_err(ProjectErrorFormatter::from(ProjectStorePlugin))?;
        RoutePath::from((ProjectRoute(&url), import.root))
            .0
            .ok_or_else(|| vmux_i18n::translate("project-name-invalid"))??;
        Ok(PendingSource::from((import.root, selected.as_path(), None)).0)
    }
}

#[derive(Component)]
struct PendingArchive {
    webview: Entity,
    url: String,
    archived: bool,
}
