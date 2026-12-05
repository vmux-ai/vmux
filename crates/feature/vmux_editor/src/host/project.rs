use super::project_store::Snapshot;
use bevy::winit::EventLoopProxyWrapper;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use vmux_api::avatar::IdenticonSpec;
use vmux_session::host::ScopeProjectionRequest;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy::tasks::Task;
use bevy_cef::prelude::UiEventPlugin;
use vmux_ecs::OperationPlugin;
use vmux_session::{CatalogSnapshot, SessionSummaryProjection};
use vmux_window::dialog::{FolderPickRequest, NativeDialogPlugin};

use super::project_form::ProjectFormPlugin;
use super::project_store::{ProjectSaved, ProjectStorePlugin, Registrations, StoreSet};
use crate::project::{
    ProjectArchiveRequest, ProjectCatalogView, ProjectCloneRequest, ProjectCollectionViewRequest,
    ProjectCreateRequest, ProjectDeleteRequest, ProjectDetailView, ProjectEntry, ProjectId,
    ProjectImportRequest, ProjectRoute, ProjectUiState, ProjectView,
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
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
        app.add_plugins((
            NativeDialogPlugin,
            vmux_ecs::UiStatePlugin::<ProjectUiState>::default(),
            ProjectStorePlugin,
            ProjectFormPlugin,
        ))
        .add_message::<vmux_layout::NewTabRequest>()
        .add_message::<vmux_layout::stack::OpenRequest>()
        .add_plugins(UiEventPlugin::<(
            ProjectCreateRequest,
            ProjectImportRequest,
            ProjectCloneRequest,
            ProjectArchiveRequest,
            ProjectDeleteRequest,
            ProjectCollectionViewRequest,
        )>::default())
        .configure_sets(
            Update,
            (ProjectUpdateSet::Catalog, ProjectUpdateSet::Operations)
                .chain()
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
    projects: vmux_ecs::profile::Projects<'w, 's>,
    registrations: Registrations<'w, 's>,
    choices: Query<'w, 's, &'static Choices>,
    pending: Query<'w, 's, (), With<ProjectCatalogTask>>,
    collections: ProjectCollectionViews<'w, 's>,
}

impl Details<'_, '_> {
    fn snapshot(
        &self,
        entity: Entity,
        id: &ProjectId,
        page: &vmux_ecs::PageMetadata,
        replacement: Option<Vec<ProjectEntry>>,
    ) -> Option<ProjectUiState> {
        let root = self.projects.path().ok()?;
        let registered = self.registrations.get(root, &id.0);
        let path = match registered {
            Some((_, cwd, _, _)) => cwd.0.clone(),
            None => self.registrations.resolve(&id.0, root)?.ok()?,
        };
        let complete = replacement.is_some();
        let mut choices = replacement.unwrap_or_else(|| {
            self.choices
                .get(entity)
                .map(|choices| choices.0.clone())
                .unwrap_or_default()
        });
        let archived = self.registrations.snapshot(root).archived;
        for choice in &mut choices {
            choice.archived = archived.contains(&choice.url);
        }
        Some(ProjectUiState {
            view: ProjectView::Detail(ProjectDetailView {
                id: id.clone(),
                identity: id.0.clone(),
                name: registered
                    .map(|(name, _, _, _)| name.as_str().to_string())
                    .unwrap_or_else(|| page.title.clone()),
                path: path.to_string_lossy().into_owned(),
                repository: registered.and_then(|(_, _, repository, _)| repository.0.clone()),
                revision: registered.map_or(0, |(_, _, _, revision)| revision.0),
                choices,
                choices_pending: !complete && self.pending.contains(entity),
            }),
            collection_view: self.collections.get(entity),
        })
    }

    fn catalog(registry: &Snapshot, branches: &HashMap<PathBuf, String>) -> ProjectUiState {
        let mut entries = Vec::new();
        for (url, record) in &registry.projects {
            if registry.hidden.contains(url) {
                continue;
            }
            let entry = ProjectEntry {
                id: ProjectId(url.clone()),
                url: url.clone(),
                name: record.name.clone(),
                path: record.directory.to_string_lossy().into_owned(),
                source: record
                    .repository
                    .clone()
                    .unwrap_or_else(|| vmux_path::DisplayPath::project(&record.directory)),
                repository: record.repository.clone(),
                revision: record.revision,
                archived: registry.archived.contains(url),
                branch: branches.get(&record.directory).cloned().unwrap_or_default(),
                ..Default::default()
            };
            entries.push(entry);
        }
        entries.sort_by(|left, right| {
            left.name
                .to_lowercase()
                .cmp(&right.name.to_lowercase())
                .then_with(|| left.path.cmp(&right.path))
        });
        ProjectUiState {
            view: ProjectView::Catalog(ProjectCatalogView {
                entries,
                operation_pending: false,
            }),
            ..Default::default()
        }
    }

    fn with_session_counts(mut state: ProjectUiState, catalog: &CatalogSnapshot) -> ProjectUiState {
        let ProjectView::Catalog(view) = &mut state.view else {
            return state;
        };
        let now = vmux_ecs::UnixMillis::now().0;
        for entry in &mut view.entries {
            let root = Path::new(&entry.path);
            entry.ongoing_sessions = 0;
            entry.stale_sessions = 0;
            for session in &catalog.sessions {
                if !Path::new(&session.cwd).starts_with(root) {
                    continue;
                }
                let projection = SessionSummaryProjection::new(session, &catalog.stages, now);
                if projection.archived {
                    continue;
                }
                if projection.stale {
                    entry.stale_sessions += 1;
                } else if !projection.terminal {
                    entry.ongoing_sessions += 1;
                }
            }
        }
        state
    }
}

#[derive(SystemParam)]
struct ProjectSources<'w, 's> {
    info: Query<'w, 's, &'static mut vmux_git::RepoInfoCache>,
    projects: vmux_ecs::profile::Projects<'w, 's>,
    registrations: Registrations<'w, 's>,
}

#[derive(SystemParam)]
struct ProjectCollectionViews<'w, 's> {
    hierarchy: vmux_layout::space::SpaceHierarchy<'w, 's>,
    values: Query<'w, 's, &'static vmux_ecs::CollectionView, With<vmux_layout::space::Space>>,
}

impl ProjectCollectionViews<'_, '_> {
    fn get(&self, entity: Entity) -> vmux_ecs::CollectionView {
        self.hierarchy
            .get(entity)
            .and_then(|space| self.values.get(space).ok())
            .copied()
            .unwrap_or_default()
    }
}

type ProjectPageRows<'w, 's> = Query<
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
>;

#[derive(Component, Clone, Default)]
struct ProjectPageCatalog {
    entries: Vec<ProjectEntry>,
    operation_pending: bool,
}

#[derive(SystemParam)]
struct ProjectPageQueries<'w, 's> {
    pages: ProjectPageRows<'w, 's>,
    choices: Query<'w, 's, &'static Choices>,
    catalogs: Query<'w, 's, &'static ProjectPageCatalog>,
    revisions: Query<'w, 's, &'static mut ProjectPageRevision>,
    collection_views: ProjectCollectionViews<'w, 's>,
}

#[derive(Component)]
struct PendingProjectOperation {
    root: PathBuf,
}

#[derive(Component)]
struct ProjectImportTask(Task<Result<Option<ProjectSaved>, String>>);

#[derive(Component)]
struct Registration;

#[derive(Component)]
struct ProjectDeleteTask(Task<Result<(), String>>);

#[derive(Component)]
struct Deletion;

#[derive(Component)]
struct DeletionResult(Result<(), String>);

pub(super) struct ProjectImport;

impl ProjectImport {
    async fn select(root: &Path) -> Result<Option<ProjectSaved>, String> {
        let selected = FolderPickRequest::default()
            .titled(vmux_ui::i18n::translate("project-import"))
            .pick()
            .await;
        let Some(selected) = selected else {
            return Ok(None);
        };
        Self::register(root, &selected)?;
        let directory = selected.canonicalize().map_err(|error| error.to_string())?;
        Ok(Some(PendingSource::new(root, &directory, None).0))
    }

    pub(super) fn register(root: &Path, selected: &Path) -> Result<PathBuf, String> {
        let selected = selected.canonicalize().map_err(|error| error.to_string())?;
        if !selected.join(".git").exists() {
            return Err(vmux_ui::i18n::translate("project-import-not-repository"));
        }
        let url = ProjectRoute::attach(root, &selected).map_err(Registrations::localize_error)?;
        ProjectRoute::route_path(&url, root)
            .ok_or_else(|| vmux_ui::i18n::translate("project-name-invalid"))?
    }
}

#[derive(Component)]
struct PendingArchive {
    webview: Entity,
    url: String,
    archived: bool,
}

impl ProjectPageQueries<'_, '_> {
    #[allow(clippy::too_many_arguments)]
    fn queue_detail(
        &mut self,
        entity: Entity,
        url: &str,
        root: &Path,
        revision: u64,
        collection_view: vmux_ecs::CollectionView,
        settings: &vmux_setting::AppSettings,
        registrations: &Registrations,
        proxy: Option<&EventLoopProxyWrapper>,
        commands: &mut Commands,
    ) {
        let Ok((_, mut page)) = self.pages.get_mut(entity) else {
            return;
        };
        let choices = self
            .choices
            .get(entity)
            .map(|choices| choices.0.clone())
            .unwrap_or_default();
        let (state, cwd) = match registrations.resolve(url, root) {
            Some(Ok(path)) => {
                let mut name = path
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_else(|| path.to_string_lossy().into_owned());
                let id = registrations
                    .canonical_id(root, url)
                    .unwrap_or_else(|| ProjectId(url.to_string()));
                commands.entity(entity).insert(id.clone());
                let registration = registrations.get(root, &id.0);
                if let Some((registration, _, _, _)) = registration {
                    name = registration.as_str().to_string();
                }
                page.title.clone_from(&name);
                (
                    ProjectUiState {
                        view: ProjectView::Detail(ProjectDetailView {
                            identity: String::new(),
                            id: id.clone(),
                            name,
                            path: registration
                                .map_or(&path, |record| &record.1.0)
                                .to_string_lossy()
                                .into_owned(),
                            repository: registration.and_then(|record| record.2.0.clone()),
                            revision: registration.map_or(0, |record| record.3.0),
                            choices_pending: choices.is_empty(),
                            choices,
                        }),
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
            None => return,
        };
        let state = state.identified();
        if let ProjectView::Catalog(catalog) = &state.view {
            commands.entity(entity).insert(ProjectPageCatalog {
                entries: catalog.entries.clone(),
                operation_pending: catalog.operation_pending,
            });
        } else {
            commands.entity(entity).remove::<ProjectPageCatalog>();
        }
        commands.entity(entity).insert(Choices(state.choices()));
        if !matches!(state.view, ProjectView::Detail(_)) {
            commands.entity(entity).remove::<ProjectId>();
        }
        if let ProjectView::Detail(detail) = &state.view {
            page.title.clone_from(&detail.name);
        }
        let seed = match &state.view {
            ProjectView::Detail(detail) if !detail.identity.is_empty() => detail.identity.as_str(),
            ProjectView::Detail(detail) => detail.path.as_str(),
            _ => url,
        };
        page.icon = vmux_api::PageIcon::favicon(IdenticonSpec::favicon_with_variant(
            seed,
            settings.appearance.project_icon,
        ));
        commands.entity(entity).remove::<ProjectCatalogTask>();
        commands.trigger(ScopeProjectionRequest {
            webview: entity,
            cwd,
        });
        commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
            entity, &state,
        ));
        if matches!(state.view, ProjectView::Detail(_)) {
            let wake = proxy.map(|proxy| (**proxy).clone());
            commands.entity(entity).insert(ProjectCatalogTask::spawn(
                root.to_path_buf(),
                revision,
                wake,
                registrations.snapshot(root),
            ));
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn queue_root(
        &mut self,
        entity: Entity,
        root: &Path,
        revision: u64,
        collection_view: vmux_ecs::CollectionView,
        registrations: &Registrations,
        proxy: Option<&EventLoopProxyWrapper>,
        commands: &mut Commands,
    ) {
        let Ok((_, mut page)) = self.pages.get_mut(entity) else {
            return;
        };
        page.title = vmux_ui::i18n::translate("layout-projects");
        page.icon = vmux_api::PageIcon::Builtin(vmux_api::BuiltinIcon::Project);
        commands.trigger(ScopeProjectionRequest {
            webview: entity,
            cwd: None,
        });
        let has_catalog = self.catalogs.contains(entity);
        if !has_catalog {
            commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                entity,
                &ProjectUiState {
                    view: ProjectView::Loading,
                    collection_view,
                },
            ));
        }
        let wake = proxy.map(|proxy| (**proxy).clone());
        commands.entity(entity).insert(ProjectCatalogTask::spawn(
            root.to_path_buf(),
            revision,
            wake,
            registrations.snapshot(root),
        ));
    }
}
