use super::{Deletion, Details, PendingSource};
use crate::host::project_store::RemoveProjectRequest;
use crate::project::{ProjectCatalogView, ProjectId, ProjectUiState, ProjectView};
use std::path::PathBuf;

use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use bevy_cef::prelude::UiInput;
use vmux_ecs::Operation;
use vmux_ecs::page::PrewarmPage;
use vmux_git::RepositoryProvisionRequest;

use super::{
    GitHubRepository, PendingArchive, ProjectDeleteTask, ProjectDeletion, ProjectImport,
    ProjectImportTask, ProjectName, ProjectOperationPages, ProjectPageCatalog, ProjectSources,
};
use crate::host::project_store::{ArchiveProjectRequest, Registrations};
use crate::project::{
    ProjectArchiveRequest, ProjectCloneRequest, ProjectCollectionViewRequest, ProjectCreateRequest,
    ProjectDeleteRequest, ProjectImportRequest, ProjectRoute,
};

pub(super) struct ActionsPlugin;

impl Plugin for ActionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(create)
            .add_observer(import)
            .add_observer(clone)
            .add_observer(archive)
            .add_observer(delete)
            .add_observer(collection_view)
            .add_observer(open_context)
            .add_systems(PreStartup, prewarm);
    }
}

fn open_context(
    request: On<vmux_ecs::workspace::ProjectContextOpenRequest>,
    mut source: ProjectSources,
    active: vmux_layout::stack::ActiveTabParam,
    workspace: vmux_layout::page_context::Context,
    space: vmux_layout::space::FocusedSpace,
    mut opens: MessageWriter<vmux_layout::stack::OpenRequest>,
    mut tabs_open: MessageWriter<vmux_layout::NewTabRequest>,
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
        && let Some(repository) = repository_info.cached(directory)
    {
        project = Some(repository.main_worktree_root().to_path_buf());
    }
    let selected = project
        .as_ref()
        .or(directory.as_ref())
        .map(|directory| vmux_path::PathIdentity::resolve(directory).into_path_buf());
    let mut url = ProjectRoute::ROOT.to_string();
    if let (Ok(root), Some(directory)) = (source.projects.path(), selected.as_deref())
        && let Some(current) = source.registrations.url_for_directory(root, directory)
    {
        url = current;
    }
    if request.open == Some(vmux_api::open_target::OpenTarget::InNewTab) {
        tabs_open.write(vmux_layout::NewTabRequest {
            url,
            pending_prompt: None,
        });
        return;
    }
    opens.write(vmux_layout::stack::OpenRequest {
        url: Some(url),
        policy: if request.force_new {
            vmux_layout::stack::OpenPolicy::NewStack
        } else {
            vmux_layout::stack::OpenPolicy::FocusReusable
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
    trigger: On<UiInput<ProjectCreateRequest>>,
    projects: vmux_ecs::profile::Projects,
    pages: ProjectOperationPages,
    mut requests: MessageWriter<RepositoryProvisionRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let Ok(root) = projects.path() else {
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
            Operation::bundle("project.create").unwrap().running(),
            PendingSource::for_provision(root, &operation),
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
    trigger: On<UiInput<ProjectImportRequest>>,
    projects: vmux_ecs::profile::Projects,
    pages: ProjectOperationPages,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let Ok(root) = projects.path() else {
        return;
    };
    let Some(pending) = pages.for_page(webview, root) else {
        return;
    };
    let state = pages.pending_state(webview);
    commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
        webview, &state,
    ));
    let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
    let root = root.to_path_buf();
    let task = IoTaskPool::get().spawn(async move {
        let result = ProjectImport::select(&root).await;
        if let Some(wake) = wake {
            let _ = wake.send_event(WinitUserEvent::WakeUp);
        }
        result
    });
    commands.spawn((
        Operation::bundle("project.import").unwrap().running(),
        ChildOf(webview),
        pending,
        ProjectImportTask(task),
    ));
}

fn clone(
    trigger: On<UiInput<ProjectCloneRequest>>,
    projects: vmux_ecs::profile::Projects,
    pages: ProjectOperationPages,
    mut requests: MessageWriter<RepositoryProvisionRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let Ok(root) = projects.path() else {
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
            Operation::bundle("project.clone").unwrap().running(),
            PendingSource::for_provision(root, &operation),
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
    trigger: On<UiInput<ProjectArchiveRequest>>,
    projects: vmux_ecs::profile::Projects,
    registrations: Registrations,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let Ok(root) = projects.path() else {
        return;
    };
    let Some(Ok(_)) = registrations.resolve(&request.url, root) else {
        return;
    };
    let Ok(operation) = Operation::bundle("project-archive") else {
        return;
    };
    commands.spawn((
        operation,
        ArchiveProjectRequest {
            root: root.to_path_buf(),
            url: request.url.clone(),
            archived: request.archived,
        },
        PendingArchive {
            webview: trigger.event().webview,
            url: request.url.clone(),
            archived: request.archived,
        },
    ));
}

fn delete(
    trigger: On<UiInput<ProjectDeleteRequest>>,
    projects: vmux_ecs::profile::Projects,
    pages: ProjectOperationPages,
    registrations: Registrations,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
    let Ok(root) = projects.path() else {
        return;
    };
    let Some(pending) = pages.for_page(webview, root) else {
        return;
    };
    let url = &trigger.event().payload.url;
    if registrations.get(root, url).is_some() {
        commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
            webview,
            &pages.pending_state(webview),
        ));
        commands.spawn((
            Operation::bundle("project.delete").unwrap().running(),
            Deletion,
            pending,
            RemoveProjectRequest {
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
    let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
    let task = IoTaskPool::get().spawn(async move {
        let result = deletion.remove();
        if let Some(wake) = wake {
            let _ = wake.send_event(WinitUserEvent::WakeUp);
        }
        result
    });
    commands.spawn((
        Operation::bundle("project.delete").unwrap().running(),
        Deletion,
        ChildOf(webview),
        pending,
        ProjectDeleteTask(task),
    ));
}

fn collection_view(
    trigger: On<UiInput<ProjectCollectionViewRequest>>,
    hierarchy: vmux_layout::space::SpaceHierarchy,
    mut views: ParamSet<(
        Query<&mut vmux_ecs::CollectionView, With<vmux_layout::space::Space>>,
        Details,
    )>,
    pages: Query<(
        &vmux_ecs::PageMetadata,
        Option<&ProjectId>,
        Option<&ProjectPageCatalog>,
    )>,
    mut commands: Commands,
) {
    let webview = trigger.event().webview;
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
