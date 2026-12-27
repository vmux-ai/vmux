use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_ecs::page::PrewarmPage;
use vmux_ecs::{JobWake, OperationBundle, OperationTarget, UiEvent};
use vmux_git::RepositoryProvisionRequest;
use vmux_project::contract::{
    ProjectArchiveRequest, ProjectCatalogView, ProjectCloneRequest, ProjectCollectionViewRequest,
    ProjectCreateRequest, ProjectDeleteRequest, ProjectImportRequest, ProjectUiState, ProjectView,
};
use vmux_project::{ProjectId, ProjectRoute};
use vmux_window::dialog::FolderPickSpec;

use super::{
    Deletion, Details, GitHubRepository, ImportDialog, PendingArchive, PendingSource,
    ProjectDeleteTask, ProjectDeletion, ProjectName, ProjectOperationPages, ProjectPageCatalog,
    ProjectSources,
};
use crate::host::project_store::{
    PendingProjectArchive, PendingProjectRemoval, ProjectRegistrations,
};

pub(super) struct ActionsPlugin;

impl Plugin for ActionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(open_context)
            .add_observer(create)
            .add_observer(import)
            .add_observer(clone)
            .add_observer(archive)
            .add_observer(delete)
            .add_observer(collection_view)
            .add_systems(PreStartup, prewarm);
    }
}

fn open_context(
    request: On<vmux_contract::workspace::ProjectContextOpenRequest>,
    mut source: ProjectSources,
    active: vmux_contract::layout::stack::ActiveTabParam,
    workspace: vmux_contract::layout::tab::Context,
    space: vmux_contract::layout::space::FocusedSpace,
    mut opens: MessageWriter<vmux_contract::OpenRequest>,
    mut tabs_open: MessageWriter<vmux_contract::NewTabRequest>,
) {
    let mut directory = space.startup_dir().map(PathBuf::from);
    let mut project = None;
    if let Some(tab) = active.get() {
        directory = workspace.directory(tab).or(directory);
        project = workspace.project_directory(tab);
    }
    if project.is_none()
        && let Some(directory) = directory.as_ref()
        && let Ok(mut repository_info) = source.info.single_mut()
        && let Some(repository) = repository_info.store.cached(directory)
    {
        project = Some(repository.main_worktree_root().to_path_buf());
    }
    let selected = project
        .as_ref()
        .or(directory.as_ref())
        .map(|directory| PathBuf::from(vmux_path::PathIdentity::resolve(directory)));
    let mut url = ProjectRoute::ROOT.to_string();
    if let (Ok(root), Some(directory)) = (
        source
            .projects
            .single()
            .map_err(vmux_profile::ProjectsRootError::from)
            .and_then(|item| item.path()),
        selected.as_deref(),
    ) && let Some(current) =
        ProjectRegistrations(&source.registrations).url_for_directory(root, directory)
    {
        url = current;
    }
    if request.open == Some(vmux_api::open_target::OpenTarget::InNewTab) {
        tabs_open.write(vmux_contract::NewTabRequest {
            url,
            pending_prompt: None,
        });
        return;
    }
    opens.write(vmux_contract::OpenRequest {
        url: Some(url),
        policy: if request.force_new {
            vmux_contract::OpenPolicy::NewStack
        } else {
            vmux_contract::OpenPolicy::FocusReusable
        },
    });
}
fn prewarm(mut commands: Commands) {
    commands.spawn(PrewarmPage::host(
        "projects",
        ProjectRoute::ROOT,
        "Projects",
        1,
    ));
}

fn create(
    trigger: On<UiEvent<ProjectCreateRequest>>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    pages: ProjectOperationPages,
    mut requests: MessageWriter<RepositoryProvisionRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(root) = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    let Some(pending) = pages.for_page(webview, root) else {
        return;
    };
    let operation = match ProjectName::parse(&trigger.event().payload.name)
        .and_then(|name| name.provision(root))
    {
        Ok(operation) => operation,
        Err(error) => {
            commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                webview,
                &ProjectUiState {
                    view: ProjectView::Error(error),
                    ..Default::default()
                },
            ));
            return;
        }
    };
    let state = pages.pending_state(webview);
    commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
        webview, &state,
    ));
    let requester = commands
        .spawn((
            OperationBundle::try_new("project.create")
                .unwrap()
                .running(),
            PendingSource::from((root, &operation)),
            ChildOf(webview),
            pending,
        ))
        .id();
    requests.write(RepositoryProvisionRequest {
        requester,
        operation,
    });
}

fn import(
    trigger: On<UiEvent<ProjectImportRequest>>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    pages: ProjectOperationPages,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(root) = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    let Some(pending) = pages.for_page(webview, root) else {
        return;
    };
    let state = pages.pending_state(webview);
    commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
        webview, &state,
    ));
    let operation = commands
        .spawn((
            OperationBundle::try_new("project.import")
                .unwrap()
                .running(),
            ChildOf(webview),
            pending,
        ))
        .id();
    let dialog = commands
        .spawn((
            OperationBundle::try_new("project.import.dialog").unwrap(),
            ChildOf(operation),
            OperationTarget::new(webview),
            FolderPickSpec::default().titled(vmux_i18n::translate("project-import")),
        ))
        .id();
    commands.entity(operation).insert(ImportDialog(dialog));
}

fn clone(
    trigger: On<UiEvent<ProjectCloneRequest>>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    pages: ProjectOperationPages,
    mut requests: MessageWriter<RepositoryProvisionRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(root) = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    let Some(pending) = pages.for_page(webview, root) else {
        return;
    };
    let operation = match GitHubRepository::parse(&trigger.event().payload.repository)
        .and_then(|repository| repository.provision(root))
    {
        Ok(operation) => operation,
        Err(error) => {
            commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                webview,
                &ProjectUiState {
                    view: ProjectView::Error(error),
                    ..Default::default()
                },
            ));
            return;
        }
    };
    let state = pages.pending_state(webview);
    commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
        webview, &state,
    ));
    let requester = commands
        .spawn((
            OperationBundle::try_new("project.clone").unwrap().running(),
            PendingSource::from((root, &operation)),
            ChildOf(webview),
            pending,
        ))
        .id();
    requests.write(RepositoryProvisionRequest {
        requester,
        operation,
    });
}

fn archive(
    trigger: On<UiEvent<ProjectArchiveRequest>>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    registrations: vmux_project::Registrations,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let Ok(root) = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    let Some(Ok(_)) = ProjectRegistrations(&registrations).resolve(&request.url, root) else {
        return;
    };
    let Ok(operation) = OperationBundle::try_new("project-archive") else {
        return;
    };
    commands.spawn((
        operation,
        PendingProjectArchive {
            root: root.to_path_buf(),
            url: request.url.clone(),
            archived: request.archived,
        },
        PendingArchive {
            webview: trigger.event().page,
            url: request.url.clone(),
            archived: request.archived,
        },
    ));
}

fn delete(
    trigger: On<UiEvent<ProjectDeleteRequest>>,
    projects: Query<vmux_profile::ProjectsRootQuery, vmux_profile::ProjectsRootFilter>,
    pages: ProjectOperationPages,
    registrations: vmux_project::Registrations,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(root) = projects
        .single()
        .map_err(vmux_profile::ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    let Some(pending) = pages.for_page(webview, root) else {
        return;
    };
    let url = &trigger.event().payload.url;
    if ProjectRegistrations(&registrations)
        .get(root, url)
        .is_some()
    {
        commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
            webview,
            &pages.pending_state(webview),
        ));
        commands.spawn((
            OperationBundle::try_new("project.delete")
                .unwrap()
                .running(),
            Deletion,
            pending,
            PendingProjectRemoval {
                root: root.to_path_buf(),
                url: url.clone(),
            },
        ));
        return;
    }
    let deletion = match ProjectDeletion::resolve(root, &trigger.event().payload.url) {
        Ok(deletion) => deletion,
        Err(error) => {
            commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                webview,
                &ProjectUiState {
                    view: ProjectView::Error(error),
                    ..Default::default()
                },
            ));
            return;
        }
    };
    let mut state = pages.pending_state(webview);
    if let ProjectView::Catalog(catalog) = &mut state.view {
        catalog
            .entries
            .retain(|entry| entry.url != trigger.event().payload.url);
    }
    commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
        webview, &state,
    ));
    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
    let task = IoTaskPool::get().spawn(async move {
        let result = deletion.remove();
        if let Some(wake) = wake {
            wake.wake();
        }
        result
    });
    commands.spawn((
        OperationBundle::try_new("project.delete")
            .unwrap()
            .running(),
        Deletion,
        ChildOf(webview),
        pending,
        ProjectDeleteTask(task),
    ));
}

fn collection_view(
    trigger: On<UiEvent<ProjectCollectionViewRequest>>,
    hierarchy: vmux_contract::layout::space::SpaceHierarchy,
    mut views: ParamSet<(
        Query<&mut vmux_ecs::CollectionView, With<vmux_contract::layout::space::Space>>,
        Details,
    )>,
    pages: Query<(
        &vmux_ecs::PageMetadata,
        Option<&ProjectId>,
        Option<&ProjectPageCatalog>,
    )>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Some(space) = hierarchy.get(webview) else {
        return;
    };
    let view = trigger.event().payload.view;
    if let Ok(mut current) = views.p0().get_mut(space) {
        *current = view;
    }
    let mut state = match pages.get(webview) {
        Ok((_, _, Some(catalog))) => ProjectUiState {
            view: ProjectView::Catalog(ProjectCatalogView {
                entries: catalog.entries.clone(),
                operation_pending: catalog.operation_pending,
            }),
            collection_view: view,
        },
        Ok((page, Some(id), None)) => views
            .p1()
            .snapshot(webview, id, page, None)
            .unwrap_or_default(),
        _ => ProjectUiState::default(),
    };
    state.collection_view = view;
    commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
        webview, &state,
    ));
}
