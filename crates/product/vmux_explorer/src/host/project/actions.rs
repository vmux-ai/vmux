use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_contract::layout::space::{Space, SpaceHierarchy};
use vmux_ecs::page::PrewarmPage;
use vmux_ecs::{
    CollectionView, JobWake, OperationBundle, OperationTarget, OperationTargetRevision,
    PageMetadata, UiEvent, UiStateWrite,
};
use vmux_git::RepositoryProvisionRequest;
use vmux_profile::{ProjectsRootError, ProjectsRootFilter, ProjectsRootQuery};
use vmux_project::contract::{
    ProjectArchiveRequest, ProjectCatalogView, ProjectCloneRequest, ProjectCreateRequest,
    ProjectDeleteRequest, ProjectImportRequest, ProjectUiState, ProjectView,
};
use vmux_project::{ProjectRoute, RecordLookup, RegistrationData, RegistrationFilter};
use vmux_window::dialog::FolderPickSpec;

use super::{
    Deletion, GitHubRepository, ImportDialog, PendingArchive, PendingProjectOperation,
    PendingSource, ProjectDeleteTask, ProjectDeletion, ProjectName, ProjectPageCatalog,
    ProjectPageRevision,
};
use crate::host::project_store::{
    PendingProjectArchive, PendingProjectRemoval, ProjectRegistrations,
};

pub(super) struct ActionsPlugin;

impl Plugin for ActionsPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(publish_pending_catalog)
            .add_observer(create)
            .add_observer(import)
            .add_observer(clone)
            .add_observer(archive)
            .add_observer(delete)
            .add_systems(PreStartup, prewarm);
    }
}

#[derive(EntityEvent)]
struct PublishPendingCatalog {
    #[event_target]
    webview: Entity,
    exclude_url: Option<String>,
}

fn publish_pending_catalog(
    trigger: On<PublishPendingCatalog>,
    catalogs: Query<&ProjectPageCatalog>,
    hierarchy: SpaceHierarchy,
    collection_views: Query<&CollectionView, With<Space>>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let webview = event.webview;
    let collection_view = hierarchy
        .get(webview)
        .and_then(|space| collection_views.get(space).ok())
        .copied()
        .unwrap_or_default();
    let mut state = match catalogs.get(webview) {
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
    };
    if let Some(excluded) = &event.exclude_url
        && let ProjectView::Catalog(catalog) = &mut state.view
    {
        catalog.entries.retain(|entry| &entry.url != excluded);
    }
    commands.trigger(UiStateWrite::<ProjectUiState>::from_event(webview, &state));
}

fn prewarm(mut commands: Commands) {
    commands.spawn(PrewarmPage::host(
        "projects",
        crate::PROJECTS_ROOT,
        "Projects",
        1,
    ));
}

fn create(
    trigger: On<UiEvent<ProjectCreateRequest>>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    pages: Query<(&PageMetadata, &ProjectPageRevision)>,
    pending_ops: Query<&OperationTarget, With<PendingProjectOperation>>,
    mut requests: MessageWriter<RepositoryProvisionRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(root) = projects
        .single()
        .map_err(ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    if pending_ops
        .iter()
        .any(|operation| operation.entity() == webview)
    {
        return;
    }
    let Ok((page, revision)) = pages.get(webview) else {
        return;
    };
    if !<&str>::try_from(ProjectRoute(&page.url))
        .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
    {
        return;
    }
    let pending = (
        PendingProjectOperation {
            root: root.to_path_buf(),
        },
        OperationTarget::new(webview),
        OperationTargetRevision(revision.value),
    );
    let operation =
        match ProjectName::try_from(trigger.event().payload.name.as_str()).and_then(|name| {
            let destination = root.join(&name.0);
            if destination.exists() {
                return Err(vmux_i18n::translate("project-already-exists"));
            }
            Ok(vmux_git::RepositoryProvisionOperation::Initialize {
                destination,
                initial_branch: "main".to_string(),
            })
        }) {
            Ok(operation) => operation,
            Err(error) => {
                commands.trigger(UiStateWrite::<ProjectUiState>::from_event(
                    webview,
                    &ProjectUiState {
                        view: ProjectView::Error(error),
                        ..Default::default()
                    },
                ));
                return;
            }
        };
    commands.trigger(PublishPendingCatalog {
        webview,
        exclude_url: None,
    });
    let requester = commands
        .spawn((
            OperationBundle::named("project.create").running(),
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
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    pages: Query<(&PageMetadata, &ProjectPageRevision)>,
    pending_ops: Query<&OperationTarget, With<PendingProjectOperation>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(root) = projects
        .single()
        .map_err(ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    if pending_ops
        .iter()
        .any(|operation| operation.entity() == webview)
    {
        return;
    }
    let Ok((page, revision)) = pages.get(webview) else {
        return;
    };
    if !<&str>::try_from(ProjectRoute(&page.url))
        .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
    {
        return;
    }
    let pending = (
        PendingProjectOperation {
            root: root.to_path_buf(),
        },
        OperationTarget::new(webview),
        OperationTargetRevision(revision.value),
    );
    commands.trigger(PublishPendingCatalog {
        webview,
        exclude_url: None,
    });
    let operation = commands
        .spawn((
            OperationBundle::named("project.import").running(),
            ChildOf(webview),
            pending,
        ))
        .id();
    let dialog = commands
        .spawn((
            OperationBundle::named("project.import.dialog"),
            ChildOf(operation),
            OperationTarget::new(webview),
            FolderPickSpec {
                title: Some(vmux_i18n::translate("project-import")),
                directory: None,
            },
        ))
        .id();
    commands.entity(operation).insert(ImportDialog(dialog));
}

fn clone(
    trigger: On<UiEvent<ProjectCloneRequest>>,
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    pages: Query<(&PageMetadata, &ProjectPageRevision)>,
    pending_ops: Query<&OperationTarget, With<PendingProjectOperation>>,
    mut requests: MessageWriter<RepositoryProvisionRequest>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(root) = projects
        .single()
        .map_err(ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    if pending_ops
        .iter()
        .any(|operation| operation.entity() == webview)
    {
        return;
    }
    let Ok((page, revision)) = pages.get(webview) else {
        return;
    };
    if !<&str>::try_from(ProjectRoute(&page.url))
        .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
    {
        return;
    }
    let pending = (
        PendingProjectOperation {
            root: root.to_path_buf(),
        },
        OperationTarget::new(webview),
        OperationTargetRevision(revision.value),
    );
    let operation = match GitHubRepository::try_from(trigger.event().payload.repository.as_str())
        .and_then(|repository| {
            let destination = root
                .join("github.com")
                .join(&repository.owner)
                .join(&repository.name);
            if !vmux_path::PathIdentity::resolve(&destination)
                .as_path()
                .starts_with(vmux_path::PathIdentity::resolve(root).as_path())
            {
                return Err(vmux_i18n::translate("project-clone-invalid"));
            }
            if destination.exists() {
                return Err(vmux_i18n::translate("project-already-exists"));
            }
            Ok(vmux_git::RepositoryProvisionOperation::Clone {
                remote: repository.remote,
                destination,
            })
        }) {
        Ok(operation) => operation,
        Err(error) => {
            commands.trigger(UiStateWrite::<ProjectUiState>::from_event(
                webview,
                &ProjectUiState {
                    view: ProjectView::Error(error),
                    ..Default::default()
                },
            ));
            return;
        }
    };
    commands.trigger(PublishPendingCatalog {
        webview,
        exclude_url: None,
    });
    let requester = commands
        .spawn((
            OperationBundle::named("project.clone").running(),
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
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut commands: Commands,
) {
    let request = &trigger.event().payload;
    let Ok(root) = projects
        .single()
        .map_err(ProjectsRootError::from)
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
    projects: Query<ProjectsRootQuery, ProjectsRootFilter>,
    pages: Query<(&PageMetadata, &ProjectPageRevision)>,
    pending_ops: Query<&OperationTarget, With<PendingProjectOperation>>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
    let Ok(root) = projects
        .single()
        .map_err(ProjectsRootError::from)
        .and_then(|item| item.path())
    else {
        return;
    };
    if pending_ops
        .iter()
        .any(|operation| operation.entity() == webview)
    {
        return;
    }
    let Ok((page, revision)) = pages.get(webview) else {
        return;
    };
    if !<&str>::try_from(ProjectRoute(&page.url))
        .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
    {
        return;
    }
    let pending = (
        PendingProjectOperation {
            root: root.to_path_buf(),
        },
        OperationTarget::new(webview),
        OperationTargetRevision(revision.value),
    );
    let url = &trigger.event().payload.url;
    let resolved_root = vmux_path::PathIdentity::resolve(root);
    if RecordLookup::from((&registrations, resolved_root.as_path(), url.as_str()))
        .0
        .is_some()
    {
        commands.trigger(PublishPendingCatalog {
            webview,
            exclude_url: None,
        });
        commands.spawn((
            OperationBundle::named("project.delete").running(),
            Deletion,
            pending,
            PendingProjectRemoval {
                root: root.to_path_buf(),
                url: url.clone(),
            },
        ));
        return;
    }
    let deletion = match ProjectDeletion::try_from((root, url.as_str())) {
        Ok(deletion) => deletion,
        Err(error) => {
            commands.trigger(UiStateWrite::<ProjectUiState>::from_event(
                webview,
                &ProjectUiState {
                    view: ProjectView::Error(error),
                    ..Default::default()
                },
            ));
            return;
        }
    };
    commands.trigger(PublishPendingCatalog {
        webview,
        exclude_url: Some(url.clone()),
    });
    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
    let task = IoTaskPool::get().spawn(async move {
        let result = if deletion.imported {
            crate::storage::ExplorerStorage(&deletion.path)
                .remove_file()
                .map_err(|error| error.to_string())
        } else {
            crate::storage::ExplorerStorage(&deletion.path)
                .remove_dir_all()
                .map_err(|error| error.to_string())
        };
        if let Some(wake) = wake {
            wake.wake();
        }
        result
    });
    commands.spawn((
        OperationBundle::named("project.delete").running(),
        Deletion,
        ChildOf(webview),
        pending,
        ProjectDeleteTask(task),
    ));
}
