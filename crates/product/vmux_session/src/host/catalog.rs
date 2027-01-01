use std::collections::{HashMap, HashSet};
use std::env;
use std::path::{self, Path, PathBuf};
use vmux_api::session::{SessionManagerFilter, SessionManagerRoute, SessionRouteUrl};
use vmux_ecs::UiIpcEventPlugin;

use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_contract::git_url::BuiltGitPageUrl;
use vmux_ecs::page::PageReady;
use vmux_ecs::{
    CascadeRemovePlugin, KeyboardOwner, OperationBundle, OperationState, OperationTarget,
    PageMetadata, PageOpenRequest, PageOpenSet, PageOpenTarget, UiStatePlugin, UiStateWrite,
};
use vmux_git::{RepoInfoCache, RepoInfoCached, RepoInfoPathsObserved};
use vmux_session::{CatalogSnapshot, CreateRequest, Created, Route, SessionId};
use vmux_ui::i18n::translate;
use vmux_window::dialog::{FolderPickOutcome, FolderPickSpec, NativeDialogPlugin, NativeDialogSet};

use actions::ActionsPlugin;
use publish::PublishPlugin;
pub(super) use queries::SessionScopeView;
pub use queries::{ScopeProjectionRequest, SessionCatalogView, SessionManagerView};
use queries::{SessionCatalogUiStateComponent, SessionDetailUiStateComponent, SessionDetailView};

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
        app.init_resource::<DirectoryRevision>()
            .add_plugins((
                NativeDialogPlugin,
                crate::catalog::CatalogTrackingPlugin,
                super::manager::ManagerPlugin,
                ActionsPlugin,
                PublishPlugin,
                CascadeRemovePlugin::<SessionManagerView, SessionCatalogUiStateComponent>::default(
                ),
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
            .configure_sets(
                PostUpdate,
                (crate::catalog::CatalogTrackSet, RepositoriesSet, PublishSet).chain(),
            )
            .add_observer(create)
            .add_observer(choose_directory)
            .add_observer(open_created)
            .add_systems(Update, cleanup_inactive_views.in_set(CleanupViewsSet))
            .add_systems(
                Update,
                finish_directory_pickers.after(NativeDialogSet::Collect),
            )
            .add_systems(
                PostUpdate,
                observe_repositories
                    .run_if(has_active_view)
                    .in_set(RepositoriesSet),
            );
        let world = app.world_mut();
        if world.query::<&PendingOpens>().iter(world).next().is_none() {
            world.spawn((Name::new("Pending session opens"), PendingOpens::default()));
        }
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

#[derive(Component, Default)]
struct PendingOpens(HashMap<SessionId, Entity>);

#[derive(Resource, Default)]
struct DirectoryRevision(u64);

#[derive(Component)]
struct PendingDirectoryPicker {
    webview: Entity,
}

fn has_active_view(
    active: Query<
        (),
        (
            With<SessionCatalogView>,
            With<PageReady>,
            With<KeyboardOwner>,
        ),
    >,
) -> bool {
    !active.is_empty()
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
        env::current_dir()
            .ok()
            .filter(|path| path.is_dir())
            .or_else(|| {
                vmux_path::UserHome::try_from(())
                    .ok()
                    .map(PathBuf::from)
                    .filter(|path| path.is_dir())
            })
            .unwrap_or_else(|| PathBuf::from("/"))
    }
}

#[derive(Clone, Copy)]
struct SessionProject<'a> {
    path: &'a Path,
    managed: bool,
}

impl From<SessionProject<'_>> for PathBuf {
    fn from(project: SessionProject<'_>) -> Self {
        if project.managed {
            for ancestor in project.path.ancestors() {
                if ancestor
                    .file_name()
                    .is_some_and(|name| name == ".worktrees")
                {
                    return ancestor.parent().unwrap_or(project.path).to_path_buf();
                }
            }
        }
        project.path.to_path_buf()
    }
}

impl From<SessionProject<'_>> for String {
    fn from(project: SessionProject<'_>) -> Self {
        if !project.managed {
            return String::new();
        }
        PathBuf::from(project)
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
            let path::Component::Normal(component) = component else {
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
    managers: Query<(&ChildOf, Option<&PageMetadata>), With<SessionManagerView>>,
    If(mut pending): If<Single<&mut PendingOpens>>,
    mut requests: MessageWriter<CreateRequest>,
) {
    let Ok((parent, metadata)) = managers.get(trigger.event().page) else {
        return;
    };
    let request = &trigger.event().payload;
    let Ok(cwd) = PathBuf::from(&request.cwd).canonicalize() else {
        return;
    };
    if !cwd.is_dir() {
        return;
    }
    let agent = metadata.and_then(|metadata| {
        Option::<String>::from(SessionManagerFilter(
            SessionManagerRoute(&metadata.url),
            "agent",
        ))
        .map(crate::AgentId)
    });
    let request = CreateRequest {
        name: request.name.clone(),
        description: request.description.clone(),
        cwd,
        agent,
        ..Default::default()
    };
    pending.0.insert(request.id.clone(), parent.parent());
    requests.write(request);
}

fn choose_directory(
    trigger: On<vmux_ecs::UiEvent<SessionsChooseDirectory>>,
    managers: Query<(), With<SessionManagerView>>,
    pending: Query<&PendingDirectoryPicker>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    if !managers.contains(webview) || pending.iter().any(|picker| picker.webview == webview) {
        return;
    }
    let project_root = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(<&Path>::try_from)
        .ok()
        .map(Path::to_path_buf);
    let initial = PathBuf::from(DirectoryPicker {
        requested: &trigger.event().payload.current_dir,
        projects: project_root.as_deref(),
    });
    commands.spawn((
        OperationBundle::named("session.directory_picker"),
        OperationTarget::new(webview),
        PendingDirectoryPicker { webview },
        FolderPickSpec {
            title: Some(translate("sessions-directory-choose")),
            directory: Some(initial),
        },
    ));
}

fn finish_directory_pickers(
    pending: Populated<(
        Entity,
        &PendingDirectoryPicker,
        Option<&FolderPickOutcome>,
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
    If(mut pending): If<Single<&mut PendingOpens>>,
    mut opens: MessageWriter<PageOpenRequest>,
) {
    let event = trigger.event();
    let Some(stack) = pending.0.remove(&event.id) else {
        return;
    };
    opens.write(PageOpenRequest {
        target: PageOpenTarget::Stack(stack),
        url: String::from(SessionRouteUrl(&Route::Session(event.id.clone()), "vmux")),
        request_id: None,
    });
}

pub(super) struct RepositorySnapshot<'a> {
    pub(super) catalog: &'a CatalogSnapshot,
    pub(super) projects_root: Option<&'a Path>,
    pub(super) cache: Option<&'a mut RepoInfoCache>,
}

impl From<RepositorySnapshot<'_>> for SessionRepositories {
    fn from(
        RepositorySnapshot {
            catalog,
            projects_root,
            mut cache,
        }: RepositorySnapshot<'_>,
    ) -> Self {
        let mut sessions = Vec::with_capacity(catalog.sessions.len());
        let mut directories: HashMap<(&str, bool), SessionRepository> = HashMap::new();
        for session in &catalog.sessions {
            let key = (session.cwd.as_str(), session.managed);
            if let Some(repository) = directories.get(&key) {
                let mut repository = repository.clone();
                repository.id = session.id.clone();
                sessions.push(repository);
                continue;
            }
            let path = Path::new(&session.cwd);
            let info = cache
                .as_deref_mut()
                .and_then(|cache| RepoInfoCached::from((&mut cache.store, path)).0);
            let repository = match info {
                Some(info) => SessionRepository {
                    project_identity: <&Path>::from(&info).to_string_lossy().into_owned(),
                    id: session.id.clone(),
                    project: String::from(&info),
                    project_url: String::from(ProjectUrl {
                        root: projects_root,
                        path: <&Path>::from(&info),
                    }),
                    branch: info.branch,
                    url: BuiltGitPageUrl::from(info.repo_root.as_path())
                        .0
                        .unwrap_or_default(),
                },
                None => {
                    let project = SessionProject {
                        path,
                        managed: session.managed,
                    };
                    let root = PathBuf::from(project);
                    SessionRepository {
                        project_identity: root.to_string_lossy().into_owned(),
                        id: session.id.clone(),
                        project: String::from(project),
                        project_url: String::from(ProjectUrl {
                            root: projects_root,
                            path: &root,
                        }),
                        branch: String::new(),
                        url: (!session.cwd.is_empty())
                            .then(|| BuiltGitPageUrl::from(path).0)
                            .flatten()
                            .unwrap_or_default(),
                    }
                }
            };
            directories.insert(key, repository.clone());
            sessions.push(repository);
        }
        Self {
            ready: true,
            sessions,
        }
    }
}

fn observe_repositories(
    mut revision: ResMut<crate::catalog::CatalogRevision>,
    sources: crate::catalog::CatalogSources,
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
) {
    let catalog_changed = revision.repositories_seen != revision.current;
    revision.repositories_seen = revision.current;
    if active.is_empty() {
        return;
    }
    let cache_changed = cache.as_ref().is_some_and(|cache| cache.is_changed());
    if !catalog_changed && !cache_changed && claimed.is_empty() {
        return;
    }
    let snapshot = sources.snapshot();
    let Some(cache) = cache.as_mut() else {
        return;
    };
    let cache = cache.bypass_change_detection();
    let mut paths = Vec::new();
    let mut unique = HashSet::new();
    for session in &snapshot.sessions {
        if !session.cwd.is_empty() && unique.insert(&session.cwd) {
            paths.push(PathBuf::from(&session.cwd));
        }
    }
    for owner in &active {
        let _ = RepoInfoPathsObserved::from((&mut cache.store, owner, paths.iter().cloned()));
    }
}

fn cleanup_inactive_views(
    views: Populated<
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
