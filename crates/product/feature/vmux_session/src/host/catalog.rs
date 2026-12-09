use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_cef::prelude::{UiEventPlugin, UiInput};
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
            .init_resource::<CatalogSnapshot>()
            .init_resource::<SessionRepositories>()
            .add_plugins((
                NativeDialogPlugin,
                super::manager::ManagerPlugin,
                ActionsPlugin,
                PublishPlugin,
            ))
            .add_plugins(UiStatePlugin::<SessionCatalogUiState>::default())
            .add_plugins(UiStatePlugin::<SessionDetailUiState>::default())
            .add_plugins(UiStatePlugin::<SessionScopeUiState>::default())
            .add_plugins(UiEventPlugin::<(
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
                sync_repositories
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

struct DirectoryRevisionMut<'a>(&'a mut DirectoryRevision);

impl DirectoryRevisionMut<'_> {
    fn next(&mut self) -> u64 {
        self.0.0 = self.0.0.wrapping_add(1).max(1);
        self.0.0
    }
}

#[derive(Component)]
struct PendingDirectoryPicker {
    webview: Entity,
}

struct DirectoryPicker;

impl DirectoryPicker {
    fn initial_directory(requested: &str, projects: Option<&Path>) -> PathBuf {
        let mut requested = PathBuf::from(requested);
        while !requested.as_os_str().is_empty() && !requested.is_dir() {
            requested.pop();
        }
        if requested.is_dir() {
            return requested;
        }
        if let Some(projects) = projects.filter(|path| path.is_dir()) {
            return projects.to_path_buf();
        }
        std::env::current_dir()
            .ok()
            .filter(|path| path.is_dir())
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .filter(|path| path.is_dir())
            })
            .unwrap_or_else(|| PathBuf::from("/"))
    }
}

struct SessionProject;

impl SessionProject {
    fn root(path: &Path, managed: bool) -> PathBuf {
        if managed {
            for ancestor in path.ancestors() {
                if ancestor
                    .file_name()
                    .is_some_and(|name| name == ".worktrees")
                {
                    return ancestor.parent().unwrap_or(path).to_path_buf();
                }
            }
        }
        path.to_path_buf()
    }

    fn fallback(path: &Path, managed: bool) -> String {
        if !managed {
            return String::new();
        }
        Self::root(path, managed)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default()
    }

    fn url(root: Option<&Path>, path: &Path) -> String {
        let Some(root) = root else {
            return String::new();
        };
        let Ok(relative) = path.strip_prefix(root) else {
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
    trigger: On<UiInput<SessionsCreate>>,
    parents: Query<&ChildOf>,
    views: CatalogViews,
    mut pending: ResMut<PendingOpens>,
    mut requests: MessageWriter<CreateRequest>,
) {
    if !views.manager_contains(trigger.event().webview) {
        return;
    }
    let Ok(parent) = parents.get(trigger.event().webview) else {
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
        views.agent(trigger.event().webview),
    );
    pending.0.insert(request.id.clone(), parent.parent());
    requests.write(request);
}

fn choose_directory(
    trigger: On<UiInput<SessionsChooseDirectory>>,
    views: CatalogViews,
    pending: Query<&PendingDirectoryPicker>,
    projects: vmux_ecs::profile::Projects,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    if !views.manager_contains(webview) || pending.iter().any(|picker| picker.webview == webview) {
        return;
    }
    let project_root = projects.path().ok().map(Path::to_path_buf);
    let initial = DirectoryPicker::initial_directory(
        &trigger.event().payload.current_dir,
        project_root.as_deref(),
    );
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
                commands.trigger(UiStateWrite::<ChatUiState>::from_event(
                    picker.webview,
                    &SessionDirectorySelection {
                        revision: DirectoryRevisionMut(&mut revision).next(),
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

fn sync_repositories(
    catalog: Res<CatalogSnapshot>,
    sources: crate::catalog::CatalogSources,
    projects: vmux_ecs::profile::Projects,
    mut cache: Option<Single<&mut RepoInfoCache>>,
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
    mut repositories: ResMut<SessionRepositories>,
) {
    if active.is_empty() {
        return;
    }
    let cache_changed = cache.as_ref().is_some_and(|cache| cache.is_changed());
    let claimed = !claimed.is_empty();
    if !catalog.is_changed() && !cache_changed && !claimed {
        return;
    }
    let catalog = sources.snapshot();
    if let Some(cache) = cache.as_mut() {
        let cache = cache.bypass_change_detection();
        let mut paths = Vec::new();
        let mut unique = HashSet::new();
        for session in &catalog.sessions {
            if !session.cwd.is_empty() && unique.insert(&session.cwd) {
                paths.push(PathBuf::from(&session.cwd));
            }
        }
        for owner in &active {
            vmux_git::RepoInfoCacheMut(&mut cache)
                .observe_active_paths(owner, paths.iter().cloned());
        }
    }
    let mut sessions = Vec::with_capacity(catalog.sessions.len());
    let mut directories: HashMap<(&str, bool), SessionRepository> = HashMap::new();
    let projects_root = projects.path().ok();
    for session in &catalog.sessions {
        let key = (session.cwd.as_str(), session.managed);
        if let Some(repository) = directories.get(&key) {
            let mut repository = repository.clone();
            repository.id = session.id.clone();
            sessions.push(repository);
            continue;
        }
        let path = Path::new(&session.cwd);
        let info = cache.as_mut().and_then(|cache| {
            vmux_git::RepoInfoCacheMut(cache.bypass_change_detection()).cached(path)
        });
        let repository = match info {
            Some(info) => SessionRepository {
                project_identity: info.main_worktree_root().to_string_lossy().into_owned(),
                id: session.id.clone(),
                project: info.main_worktree_name(),
                project_url: SessionProject::url(projects_root, info.main_worktree_root()),
                branch: info.branch,
                url: vmux_git::GitUrl::from_path(&info.repo_root).unwrap_or_default(),
            },
            None => SessionRepository {
                project_identity: SessionProject::root(path, session.managed)
                    .to_string_lossy()
                    .into_owned(),
                id: session.id.clone(),
                project: SessionProject::fallback(path, session.managed),
                project_url: SessionProject::url(
                    projects_root,
                    &SessionProject::root(path, session.managed),
                ),
                branch: String::new(),
                url: (!session.cwd.is_empty())
                    .then(|| vmux_git::GitUrl::from_path(path))
                    .flatten()
                    .unwrap_or_default(),
            },
        };
        directories.insert(key, repository.clone());
        sessions.push(repository);
    }
    let next = SessionRepositories {
        ready: true,
        sessions,
    };
    if *repositories != next {
        *repositories = next;
    }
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
