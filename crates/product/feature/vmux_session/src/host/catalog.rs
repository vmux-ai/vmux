use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use vmux_ecs::UiIpcEventPlugin;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::page::Activity;
use vmux_ecs::{
    KeyboardOwner, OperationBundle, OperationState, OperationTarget, PageMetadata, PageOpenRequest,
    PageOpenSet, PageOpenTarget, UiStatePlugin, UiStateWrite,
};
use vmux_git::RepoInfoCache;
use vmux_session::{CatalogSnapshot, CreateRequest, Created, Route, SessionId};
use vmux_window::dialog::{
    FolderPickRequest, FolderPickResult, NativeDialogPlugin, NativeDialogSet,
};

use actions::ActionsPlugin;
use publish::PublishPlugin;
pub(super) use queries::{CatalogEntities, CatalogViews};
pub use queries::{ScopeProjectionRequest, SessionCatalogView, SessionManagerView};
use queries::{
    SessionCatalogUiStateComponent, SessionDetailUiStateComponent, SessionDetailView,
    SessionScopeView,
};

use super::session::SessionView;
use crate::event::{
    SessionDirectorySelection, SessionRepositories, SessionRepository, SessionsArchive,
    SessionsChooseDirectory, SessionsCleanup, SessionsCreate, SessionsDescriptionUpdate,
    SessionsOpen, SessionsRename, SessionsRestoreDeleted, SessionsStageChange,
};
use crate::state::{ChatUiState, SessionCatalogUiState, SessionDetailUiState, SessionScopeUiState};

mod actions;
mod publish;
mod queries;
#[cfg(test)]
mod tests;

pub(super) struct CatalogPlugin;

impl Plugin for CatalogPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<PendingOpens>()
            .init_resource::<DirectoryRevision>()
            .add_plugins((
                NativeDialogPlugin,
                super::manager::ManagerPlugin,
                ActionsPlugin,
                PublishPlugin,
            ))
            .add_plugins(UiStatePlugin::<SessionCatalogUiState>::default())
            .add_plugins(UiStatePlugin::<SessionDetailUiState>::default())
            .add_plugins(UiStatePlugin::<SessionScopeUiState>::default())
            .add_plugins(UiIpcEventPlugin::<(
                SessionsCreate,
                SessionsOpen,
                SessionsChooseDirectory,
                SessionsRename,
                SessionsDescriptionUpdate,
                SessionsStageChange,
                SessionsArchive,
                SessionsCleanup,
                SessionsRestoreDeleted,
            )>::default())
            .configure_sets(
                Update,
                (ManagerSyncSet, CleanupViewsSet)
                    .chain()
                    .after(PageOpenSet::HandleKnownPages),
            )
            .configure_sets(PostUpdate, (RepositoriesSet, PublishSet).chain())
            .add_observer(create)
            .add_observer(choose_directory)
            .add_observer(open_created)
            .add_observer(unpublish)
            .add_systems(Update, cleanup_inactive_views.in_set(CleanupViewsSet))
            .add_systems(
                Update,
                finish_directory_pickers.after(NativeDialogSet::Collect),
            )
            .add_systems(
                PostUpdate,
                observe_repositories
                    .run_if(Activity::<SessionCatalogView>::active)
                    .in_set(RepositoriesSet),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct ManagerSyncSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct CleanupViewsSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RepositoriesSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct PublishSet;

fn unpublish(trigger: On<Remove<SessionManagerView>>, mut commands: Commands) {
    commands
        .entity(trigger.event_target())
        .try_remove::<SessionCatalogUiStateComponent>();
}

#[derive(Resource, Default)]
struct PendingOpens(HashMap<SessionId, Entity>);

#[derive(Resource, Default)]
struct DirectoryRevision(u64);

#[derive(Component)]
struct PendingDirectoryPicker {
    webview: Entity,
}

struct DirectoryPicker<'a> {
    requested: &'a str,
    projects: Option<&'a Path>,
}

impl From<DirectoryPicker<'_>> for PathBuf {
    fn from(picker: DirectoryPicker<'_>) -> Self {
        let mut requested = PathBuf::from(picker.requested);
        while !requested.as_os_str().is_empty() && !requested.is_dir() {
            requested.pop();
        }
        if requested.is_dir() {
            return requested;
        }
        if let Some(projects) = picker.projects.filter(|path| path.is_dir()) {
            return projects.to_path_buf();
        }
        std::env::current_dir()
            .ok()
            .filter(|path| path.is_dir())
            .or_else(|| {
                vmux_path::UserHome::current()
                    .map(PathBuf::from)
                    .filter(|path| path.is_dir())
            })
            .unwrap_or_else(|| PathBuf::from("/"))
    }
}

struct SessionProject<'a> {
    path: &'a Path,
    managed: bool,
}

impl SessionProject<'_> {
    fn root(&self) -> PathBuf {
        if self.managed {
            for ancestor in self.path.ancestors() {
                if ancestor
                    .file_name()
                    .is_some_and(|name| name == ".worktrees")
                {
                    return ancestor.parent().unwrap_or(self.path).to_path_buf();
                }
            }
        }
        self.path.to_path_buf()
    }

    fn fallback(&self) -> String {
        if !self.managed {
            return String::new();
        }
        self.root()
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }
}

struct ProjectUrl<'a> {
    root: Option<&'a Path>,
    path: &'a Path,
}

impl From<ProjectUrl<'_>> for String {
    fn from(input: ProjectUrl<'_>) -> Self {
        let Some(root) = input.root else {
            return String::new();
        };
        let Ok(relative) = input.path.strip_prefix(root) else {
            return String::new();
        };
        let Ok(mut url) = url::Url::parse("vmux://projects/") else {
            return String::new();
        };
        let Ok(mut segments) = url.path_segments_mut() else {
            return String::new();
        };
        segments.pop_if_empty();
        for component in relative.components() {
            let std::path::Component::Normal(component) = component else {
                return String::new();
            };
            let Some(component) = component.to_str() else {
                return String::new();
            };
            segments.push(component);
        }
        drop(segments);
        url.into()
    }
}

fn create(
    trigger: On<vmux_ecs::UiEvent<SessionsCreate>>,
    parents: Query<&ChildOf>,
    views: CatalogViews,
    mut pending: ResMut<PendingOpens>,
    mut requests: MessageWriter<CreateRequest>,
) {
    if !views.manager_contains(trigger.event().page) {
        return;
    }
    let Ok(parent) = parents.get(trigger.event().page) else {
        return;
    };
    let request = &trigger.event().payload;
    let Ok(cwd) = PathBuf::from(&request.cwd).canonicalize() else {
        return;
    };
    if !cwd.is_dir() {
        return;
    }
    let request = CreateRequest::new(
        request.name.clone(),
        request.description.clone(),
        cwd,
        views.agent(trigger.event().page),
    );
    pending.0.insert(request.id.clone(), parent.parent());
    requests.write(request);
}

fn choose_directory(
    trigger: On<vmux_ecs::UiEvent<SessionsChooseDirectory>>,
    views: CatalogViews,
    pending: Query<&PendingDirectoryPicker>,
    projects: vmux_ecs::profile::Projects,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    if !views.manager_contains(webview) || pending.iter().any(|picker| picker.webview == webview) {
        return;
    }
    let project_root = projects.path().ok().map(Path::to_path_buf);
    let initial = PathBuf::from(DirectoryPicker {
        requested: &trigger.event().payload.current_dir,
        projects: project_root.as_deref(),
    });
    commands.spawn((
        OperationBundle::named("session.directory_picker"),
        OperationTarget::new(webview),
        PendingDirectoryPicker { webview },
        FolderPickRequest::default()
            .titled(vmux_ui::i18n::translate("sessions-directory-choose"))
            .in_directory(initial),
    ));
}

fn finish_directory_pickers(
    pending: Query<(
        Entity,
        &PendingDirectoryPicker,
        Option<&FolderPickResult>,
        &OperationState,
    )>,
    mut revision: ResMut<DirectoryRevision>,
    mut commands: Commands,
) {
    for (entity, picker, result, state) in &pending {
        if let Some(result) = result {
            if let Some(path) = result.0.as_ref().and_then(|path| path.canonicalize().ok())
                && path.is_dir()
            {
                revision.0 = revision.0.wrapping_add(1).max(1);
                commands.trigger(UiStateWrite::<ChatUiState>::from_event(
                    picker.webview,
                    &SessionDirectorySelection {
                        revision: revision.0,
                        path: path.to_string_lossy().into_owned(),
                    },
                ));
            }
            commands.entity(entity).despawn();
            continue;
        }
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands.entity(entity).despawn();
        }
    }
}

fn open_created(
    trigger: On<Created>,
    mut pending: ResMut<PendingOpens>,
    mut opens: MessageWriter<PageOpenRequest>,
) {
    let event = trigger.event();
    let Some(stack) = pending.0.remove(&event.id) else {
        return;
    };
    opens.write(PageOpenRequest {
        target: PageOpenTarget::Stack(stack),
        url: Route::Session(event.id.clone()).url(),
        request_id: None,
    });
}

#[derive(bevy_ecs::system::SystemParam)]
pub(super) struct RepositoryProjection<'w, 's> {
    projects: vmux_ecs::profile::Projects<'w, 's>,
    cache: Option<Single<'w, 's, &'static mut RepoInfoCache>>,
}

impl RepositoryProjection<'_, '_> {
    pub(super) fn is_changed(&self) -> bool {
        self.cache.as_ref().is_some_and(|cache| cache.is_changed())
    }

    pub(super) fn observe(
        &mut self,
        owners: impl IntoIterator<Item = Entity>,
        catalog: &CatalogSnapshot,
    ) {
        let Some(cache) = self.cache.as_mut() else {
            return;
        };
        let cache = cache.bypass_change_detection();
        let mut paths = Vec::new();
        let mut unique = HashSet::new();
        for session in &catalog.sessions {
            if !session.cwd.is_empty() && unique.insert(&session.cwd) {
                paths.push(PathBuf::from(&session.cwd));
            }
        }
        for owner in owners {
            cache
                .store
                .observe_active_paths(owner, paths.iter().cloned());
        }
    }

    pub(super) fn project(&mut self, catalog: &CatalogSnapshot) -> SessionRepositories {
        let mut sessions = Vec::with_capacity(catalog.sessions.len());
        let mut directories: HashMap<(&str, bool), SessionRepository> = HashMap::new();
        let projects_root = self.projects.path().ok();
        for session in &catalog.sessions {
            let key = (session.cwd.as_str(), session.managed);
            if let Some(repository) = directories.get(&key) {
                let mut repository = repository.clone();
                repository.id = session.id.clone();
                sessions.push(repository);
                continue;
            }
            let path = Path::new(&session.cwd);
            let info = self
                .cache
                .as_mut()
                .and_then(|cache| cache.bypass_change_detection().store.cached(path));
            let repository = match info {
                Some(info) => SessionRepository {
                    project_identity: info.main_worktree_root().to_string_lossy().into_owned(),
                    id: session.id.clone(),
                    project: info.main_worktree_name(),
                    project_url: String::from(ProjectUrl {
                        root: projects_root,
                        path: info.main_worktree_root(),
                    }),
                    branch: info.branch,
                    url: vmux_git::GitPageUrl::from_path(&info.repo_root)
                        .build()
                        .unwrap_or_default(),
                },
                None => {
                    let project = SessionProject {
                        path,
                        managed: session.managed,
                    };
                    let root = project.root();
                    SessionRepository {
                        project_identity: root.to_string_lossy().into_owned(),
                        id: session.id.clone(),
                        project: project.fallback(),
                        project_url: String::from(ProjectUrl {
                            root: projects_root,
                            path: &root,
                        }),
                        branch: String::new(),
                        url: (!session.cwd.is_empty())
                            .then(|| vmux_git::GitPageUrl::from_path(path).build())
                            .flatten()
                            .unwrap_or_default(),
                    }
                }
            };
            directories.insert(key, repository.clone());
            sessions.push(repository);
        }
        SessionRepositories {
            ready: true,
            sessions,
        }
    }
}

fn observe_repositories(
    mut catalog: crate::SessionCatalog,
    mut repositories: RepositoryProjection,
    active: Query<
        Entity,
        (
            With<KeyboardOwner>,
            Or<(With<SessionCatalogView>, With<SessionDetailView>)>,
        ),
    >,
    claimed: Query<
        (),
        (
            With<KeyboardOwner>,
            Or<(
                Added<SessionCatalogView>,
                Added<SessionDetailView>,
                Added<KeyboardOwner>,
            )>,
            Or<(With<SessionCatalogView>, With<SessionDetailView>)>,
        ),
    >,
) {
    let catalog_changed = catalog.is_changed();
    if active.is_empty() {
        return;
    }
    if !catalog_changed && !repositories.is_changed() && claimed.is_empty() {
        return;
    }
    let snapshot = catalog.snapshot();
    repositories.observe(active.iter(), &snapshot);
}

fn cleanup_inactive_views(
    views: Query<
        (
            Entity,
            Has<SessionManagerView>,
            Has<SessionView>,
            Has<SessionDetailView>,
            Has<SessionScopeView>,
        ),
        (With<SessionCatalogView>, Changed<PageMetadata>),
    >,
    mut commands: Commands,
) {
    for (entity, manager, chat, detail, scope) in &views {
        if detail && !chat {
            commands
                .entity(entity)
                .remove::<(SessionDetailView, SessionDetailUiStateComponent)>();
        }
        if !manager && !chat && !scope {
            commands
                .entity(entity)
                .remove::<(SessionCatalogView, SessionCatalogUiStateComponent)>();
        }
    }
}
