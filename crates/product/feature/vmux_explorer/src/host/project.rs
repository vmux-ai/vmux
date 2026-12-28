use std::collections::HashMap;
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_tasks::Task;
use vmux_api::avatar::IdenticonSpec;
use vmux_contract::workspace::{ProjectSessionActivity, ScopeProjectionRequest};
use vmux_ecs::UiEventPlugin;
use vmux_project::contract::{
    ProjectArchiveRequest, ProjectCatalogView, ProjectCloneRequest, ProjectCollectionViewRequest,
    ProjectCreateRequest, ProjectDeleteRequest, ProjectDetailView, ProjectEntry,
    ProjectImportRequest, ProjectUiState, ProjectView,
};
use vmux_project::{ProjectId, ProjectRoute};
use vmux_window::dialog::{NativeDialogPlugin, NativeDialogSet};

use super::project_form::ProjectFormPlugin;
use super::project_store::{
    ProjectRegistrations, ProjectSaved, ProjectStorePlugin, Snapshot, StoreSet,
};
pub(super) use model::{GitHubRepository, ProjectName};
use model::{
    PendingSource, ProjectCatalogTask, ProjectDeletion, ProjectOperationPages, ProjectPageRevision,
};

mod actions;
mod catalog;
mod lifecycle;
mod model;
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
            lifecycle::LifecyclePlugin,
        ));
    }
}

#[derive(Component)]
struct Choices(Vec<ProjectEntry>);

#[derive(SystemParam)]
struct Details<'w, 's> {
    projects: Query<'w, 's, vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    registrations: vmux_project::Registrations<'w, 's>,
    choices: Query<'w, 's, &'static Choices>,
    pending: Query<'w, 's, (), With<ProjectCatalogTask>>,
    hierarchy: vmux_contract::layout::space::SpaceHierarchy<'w, 's>,
    collection_views:
        Query<'w, 's, &'static vmux_ecs::CollectionView, With<vmux_contract::layout::space::Space>>,
}

impl Details<'_, '_> {
    fn snapshot(
        &self,
        entity: Entity,
        id: &ProjectId,
        page: &vmux_ecs::PageMetadata,
        replacement: Option<Vec<ProjectEntry>>,
    ) -> Option<ProjectUiState> {
        let root = self.projects.single().ok()?.path().ok()?;
        let registrations = ProjectRegistrations(&self.registrations);
        let registered = registrations.get(root, &id.0);
        let path = match registered {
            Some((_, cwd, _, _)) => cwd.0.clone(),
            None => registrations.resolve(&id.0, root)?.ok()?,
        };
        let complete = replacement.is_some();
        let mut choices = replacement
            .or_else(|| self.choices.get(entity).ok().map(|c| c.0.clone()))
            .unwrap_or_default();
        let archived = registrations.snapshot(root).archived;
        for choice in &mut choices {
            choice.archived = archived.contains(&choice.url);
        }
        let name = registered.map_or_else(|| page.title.clone(), |(n, _, _, _)| n.as_str().into());
        let collection_view = self
            .hierarchy
            .get(entity)
            .and_then(|space| self.collection_views.get(space).ok())
            .copied()
            .unwrap_or_default();
        Some(ProjectUiState {
            view: ProjectView::Detail(ProjectDetailView {
                id: id.clone(),
                identity: id.0.clone(),
                name,
                path: path.to_string_lossy().into_owned(),
                repository: registered.and_then(|(_, _, r, _)| r.0.clone()),
                revision: registered.map_or(0, |(_, _, _, r)| r.0),
                choices,
                choices_pending: !complete && self.pending.contains(entity),
            }),
            collection_view,
        })
    }

    fn catalog(registry: &Snapshot, branches: &HashMap<PathBuf, String>) -> ProjectUiState {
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
        ProjectUiState {
            view: ProjectView::Catalog(ProjectCatalogView {
                entries,
                operation_pending: false,
            }),
            ..Default::default()
        }
    }

    fn with_session_counts<'a>(
        mut state: ProjectUiState,
        sessions: impl IntoIterator<Item = &'a ProjectSessionActivity>,
    ) -> ProjectUiState {
        let ProjectView::Catalog(view) = &mut state.view else {
            return state;
        };
        for entry in &mut view.entries {
            (entry.ongoing_sessions, entry.stale_sessions) = (0, 0);
        }
        for session in sessions {
            for entry in &mut view.entries {
                if session.cwd.starts_with(Path::new(&entry.path)) {
                    entry.stale_sessions += u32::from(session.stale);
                    entry.ongoing_sessions += u32::from(!session.stale && session.ongoing);
                }
            }
        }
        state
    }
}

#[derive(SystemParam)]
struct ProjectSources<'w, 's> {
    info: Query<'w, 's, &'static mut vmux_git::RepoInfoCache>,
    projects: Query<'w, 's, vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    registrations: vmux_project::Registrations<'w, 's>,
}

#[derive(Component, Clone, Default)]
struct ProjectPageCatalog {
    entries: Vec<ProjectEntry>,
    operation_pending: bool,
}

#[derive(SystemParam)]
struct ProjectPageQueries<'w, 's> {
    pages: Query<
        'w,
        's,
        (Entity, &'static mut vmux_ecs::PageMetadata),
        (
            Or<(
                Changed<vmux_ecs::PageMetadata>,
                Without<ProjectPageRevision>,
            )>,
            Without<vmux_ecs::page::PrewarmedPage>,
        ),
    >,
    choices: Query<'w, 's, &'static Choices>,
    catalogs: Query<'w, 's, &'static ProjectPageCatalog>,
    revisions: Query<'w, 's, &'static mut ProjectPageRevision>,
    hierarchy: vmux_contract::layout::space::SpaceHierarchy<'w, 's>,
    collection_views:
        Query<'w, 's, &'static vmux_ecs::CollectionView, With<vmux_contract::layout::space::Space>>,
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

pub(super) struct ProjectImport<'a>(pub(super) &'a Path);

impl ProjectImport<'_> {
    fn save_selected(&self, selected: &Path) -> Result<ProjectSaved, String> {
        self.register(selected)?;
        let directory = selected.canonicalize().map_err(|error| error.to_string())?;
        Ok(PendingSource::from((self.0, directory.as_path(), None)).0)
    }

    pub(super) fn register(&self, selected: &Path) -> Result<PathBuf, String> {
        let selected = selected.canonicalize().map_err(|error| error.to_string())?;
        if !selected.join(".git").exists() {
            return Err(vmux_i18n::translate("project-import-not-repository"));
        }
        let url = ProjectRoute::attach("vmux", self.0, &selected)
            .map_err(ProjectRegistrations::localize_error)?;
        ProjectRoute(&url)
            .route_path(self.0)
            .ok_or_else(|| vmux_i18n::translate("project-name-invalid"))?
    }
}

#[derive(Component)]
struct PendingArchive {
    webview: Entity,
    url: String,
    archived: bool,
}

impl ProjectPageQueries<'_, '_> {
    fn queue_detail(
        &mut self,
        entity: Entity,
        url: &str,
        root: &Path,
        settings: &vmux_contract::AppearanceState,
        registrations: ProjectRegistrations<'_, '_, '_>,
        commands: &mut Commands,
    ) -> bool {
        let collection_view = self
            .hierarchy
            .get(entity)
            .and_then(|space| self.collection_views.get(space).ok())
            .copied()
            .unwrap_or_default();
        let Ok((_, mut page)) = self.pages.get_mut(entity) else {
            return false;
        };
        let choices = self
            .choices
            .get(entity)
            .map_or_else(|_| Vec::new(), |c| c.0.clone());
        let (state, cwd) = match registrations.detail_view(url, root, choices) {
            Some(Ok((detail, path))) => {
                commands.entity(entity).insert(detail.id.clone());
                (
                    ProjectUiState {
                        view: ProjectView::Detail(detail),
                        collection_view,
                    },
                    Some(path),
                )
            }
            Some(Err(error)) => (
                ProjectUiState {
                    view: ProjectView::Error(error),
                    collection_view,
                },
                None,
            ),
            None => return false,
        };
        let state = state.identified();
        commands
            .entity(entity)
            .remove::<(ProjectPageCatalog, ProjectCatalogTask)>()
            .insert(Choices(state.choices()));
        let seed = match &state.view {
            ProjectView::Detail(detail) => {
                page.title.clone_from(&detail.name);
                if detail.identity.is_empty() {
                    detail.path.as_str()
                } else {
                    detail.identity.as_str()
                }
            }
            _ => {
                commands.entity(entity).remove::<ProjectId>();
                url
            }
        };
        page.icon = vmux_api::PageIcon::favicon(IdenticonSpec::favicon_with_variant(
            seed,
            settings.project_icon,
        ));
        commands.trigger(ScopeProjectionRequest {
            webview: entity,
            cwd,
        });
        commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
            entity, &state,
        ));
        matches!(state.view, ProjectView::Detail(_))
    }

    fn queue_root(
        &mut self,
        entity: Entity,
        collection_view: vmux_ecs::CollectionView,
        commands: &mut Commands,
    ) -> bool {
        let Ok((_, mut page)) = self.pages.get_mut(entity) else {
            return false;
        };
        page.title = vmux_i18n::translate("layout-projects");
        page.icon = vmux_api::PageIcon::Builtin(vmux_api::BuiltinIcon::Project);
        commands.trigger(ScopeProjectionRequest {
            webview: entity,
            cwd: None,
        });
        if !self.catalogs.contains(entity) {
            commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                entity,
                &ProjectUiState {
                    view: ProjectView::Loading,
                    collection_view,
                },
            ));
        }
        true
    }
}
