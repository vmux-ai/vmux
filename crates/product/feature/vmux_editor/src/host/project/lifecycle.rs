use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use super::{ProjectCatalogTask, ProjectCollectionViews, ProjectPageCatalog, ProjectPageRevision};
use crate::project::{ProjectCatalogView, ProjectUiState, ProjectView};
use bevy::prelude::*;
use vmux_ecs::{
    JobWake, OperationCompleted, OperationState, OperationTarget, OperationTargetRevision,
};
use vmux_git::RepositoryProvisionCompleted;

use super::{
    Deletion, DeletionResult, PendingArchive, PendingProjectOperation, PendingSource,
    ProjectDeleteTask, ProjectImportTask, ProjectPostSet, ProjectUpdateSet, Registration,
};
use crate::host::project_store::{
    Registrations, RemoveProjectRequest, SaveProjectRequest, WriteCompleted,
};
use crate::project::ProjectRoute;

pub(super) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                finish_imports,
                finish_registrations,
                poll_deletes,
                finish_removals,
                finish_archives,
                finish_deletes,
            )
                .chain()
                .in_set(ProjectUpdateSet::Operations),
        )
        .add_systems(
            PostUpdate,
            finish_repository_operations.in_set(ProjectPostSet::Operations),
        );
    }
}

fn finish_archives(
    mut completed: MessageReader<WriteCompleted>,
    pending: Query<&PendingArchive>,
    mut states: Query<(Entity, &vmux_ecs::PageMetadata, &mut ProjectPageCatalog)>,
    collection_views: ProjectCollectionViews,
    mut commands: Commands,
) {
    for completed in completed.read() {
        let Ok(request) = pending.get(completed.requester) else {
            continue;
        };
        commands
            .entity(completed.requester)
            .remove::<PendingArchive>();
        if let Err(error) = &completed.result {
            commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                request.webview,
                &ProjectUiState {
                    view: ProjectView::Error(Registrations::localize_error(error.clone())),
                    ..Default::default()
                },
            ));
            continue;
        }
        for (entity, page, mut catalog) in &mut states {
            if !ProjectRoute::is_root(&page.url) {
                continue;
            }
            let Some(entry) = catalog
                .entries
                .iter_mut()
                .find(|entry| entry.url == request.url)
            else {
                continue;
            };
            entry.archived = request.archived;
            let current = ProjectUiState {
                view: ProjectView::Catalog(ProjectCatalogView {
                    entries: catalog.entries.clone(),
                    operation_pending: catalog.operation_pending,
                }),
                collection_view: collection_views.get(entity),
            };
            commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                entity, &current,
            ));
        }
    }
}

fn poll_deletes(
    mut tasks: Query<(Entity, &mut ProjectDeleteTask)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, mut task) in &mut tasks {
        if let Poll::Ready(result) = Future::poll(Pin::new(&mut task.0), &mut context) {
            commands
                .entity(entity)
                .remove::<ProjectDeleteTask>()
                .insert(DeletionResult(result));
        }
    }
}

fn finish_removals(
    mut completed: MessageReader<WriteCompleted>,
    pending: Query<(), With<PendingProjectOperation>>,
    mut commands: Commands,
) {
    for completed in completed.read() {
        if pending.contains(completed.requester) {
            commands.entity(completed.requester).insert(DeletionResult(
                completed
                    .result
                    .clone()
                    .map(|_| ())
                    .map_err(Registrations::localize_error),
            ));
        }
    }
}

type Deletions<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static PendingProjectOperation,
        Option<&'static OperationTarget>,
        &'static OperationTargetRevision,
        &'static OperationState,
        Option<&'static DeletionResult>,
    ),
    With<Deletion>,
>;

fn finish_deletes(
    pending: Deletions,
    pages: Query<(&vmux_ecs::PageMetadata, &ProjectPageRevision)>,
    wake: Option<Res<JobWake>>,
    registrations: Registrations,
    mut commands: Commands,
) {
    for (entity, operation, target, captured, state, result) in &pending {
        let current = if let Some(target) = target
            && pages.get(target.entity()).is_ok_and(|(page, revision)| {
                ProjectRoute::is_root(&page.url)
                    && vmux_ecs::OperationTargetRevisionOps(*captured).accepts(Some(revision.value))
            }) {
            Some(target.entity())
        } else {
            None
        };
        if matches!(state, OperationState::Canceled)
            || (!matches!(state, OperationState::Pending | OperationState::Running)
                && result.is_none())
        {
            commands.entity(entity).remove::<(
                PendingProjectOperation,
                Deletion,
                ProjectDeleteTask,
                DeletionResult,
                RemoveProjectRequest,
            )>();
            if let Some(webview) = current {
                let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
                commands.entity(webview).insert(ProjectCatalogTask::spawn(
                    operation.root.clone(),
                    captured.0,
                    wake,
                    registrations.snapshot(&operation.root),
                ));
            }
            continue;
        }
        let Some(result) = result else {
            continue;
        };
        commands.trigger(OperationCompleted::from_result(entity, &result.0));
        if let Some(webview) = current {
            match &result.0 {
                Ok(()) => {
                    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
                    commands.entity(webview).insert(ProjectCatalogTask::spawn(
                        operation.root.clone(),
                        captured.0,
                        wake,
                        registrations.snapshot(&operation.root),
                    ));
                }
                Err(error) => {
                    commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                        webview,
                        &ProjectUiState {
                            view: ProjectView::Error(error.clone()),
                            ..Default::default()
                        },
                    ));
                }
            }
        }
        commands.entity(entity).remove::<(
            PendingProjectOperation,
            Deletion,
            ProjectDeleteTask,
            DeletionResult,
        )>();
    }
}

fn finish_imports(
    mut pending: Query<(
        Entity,
        &PendingProjectOperation,
        &OperationTarget,
        &OperationTargetRevision,
        &mut ProjectImportTask,
        &OperationState,
    )>,
    pages: Query<(&vmux_ecs::PageMetadata, &ProjectPageRevision)>,
    wake: Option<Res<JobWake>>,
    registrations: Registrations,
    mut commands: Commands,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, operation, target, captured, mut task, state) in &mut pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands
                .entity(entity)
                .remove::<(PendingProjectOperation, ProjectImportTask)>();
            if pages.get(target.entity()).is_ok_and(|(page, revision)| {
                ProjectRoute::is_root(&page.url)
                    && vmux_ecs::OperationTargetRevisionOps(*captured).accepts(Some(revision.value))
            }) {
                let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
                commands
                    .entity(target.entity())
                    .insert(ProjectCatalogTask::spawn(
                        operation.root.clone(),
                        captured.0,
                        wake,
                        registrations.snapshot(&operation.root),
                    ));
            }
            continue;
        }
        let Poll::Ready(result) = Future::poll(Pin::new(&mut task.0), &mut context) else {
            continue;
        };
        if let Ok(Some(project)) = &result {
            commands
                .entity(entity)
                .remove::<(ChildOf, ProjectImportTask)>()
                .insert((
                    Registration,
                    SaveProjectRequest {
                        root: operation.root.clone(),
                        expected: 0,
                        project: project.clone(),
                    },
                ));
            continue;
        }
        let result = result.map(|_| ());
        commands.trigger(OperationCompleted::from_result(entity, &result));
        let current = pages.get(target.entity()).is_ok_and(|(page, revision)| {
            ProjectRoute::is_root(&page.url)
                && vmux_ecs::OperationTargetRevisionOps(*captured).accepts(Some(revision.value))
        });
        if current {
            match result {
                Ok(()) => {
                    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
                    commands
                        .entity(target.entity())
                        .insert(ProjectCatalogTask::spawn(
                            operation.root.clone(),
                            captured.0,
                            wake,
                            registrations.snapshot(&operation.root),
                        ));
                }
                Err(error) => {
                    commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                        target.entity(),
                        &ProjectUiState {
                            view: ProjectView::Error(error),
                            ..Default::default()
                        },
                    ));
                }
            }
        }
        commands
            .entity(entity)
            .remove::<(PendingProjectOperation, ProjectImportTask)>();
    }
}

fn finish_repository_operations(
    mut completed: MessageReader<RepositoryProvisionCompleted>,
    pending: Query<(
        &PendingProjectOperation,
        &OperationTarget,
        &OperationTargetRevision,
        &OperationState,
        Option<&PendingSource>,
    )>,
    pages: Query<(&vmux_ecs::PageMetadata, &ProjectPageRevision)>,
    wake: Option<Res<JobWake>>,
    registrations: Registrations,
    mut commands: Commands,
) {
    for completed in completed.read() {
        let Ok((operation, target, captured, state, source)) = pending.get(completed.requester)
        else {
            continue;
        };
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands
                .entity(completed.requester)
                .remove::<PendingProjectOperation>();
            if pages.get(target.entity()).is_ok_and(|(page, revision)| {
                ProjectRoute::is_root(&page.url)
                    && vmux_ecs::OperationTargetRevisionOps(*captured).accepts(Some(revision.value))
            }) {
                let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
                commands
                    .entity(target.entity())
                    .insert(ProjectCatalogTask::spawn(
                        operation.root.clone(),
                        captured.0,
                        wake,
                        registrations.snapshot(&operation.root),
                    ));
            }
            continue;
        }
        if completed.result.is_ok()
            && let Some(source) = source
        {
            commands
                .entity(completed.requester)
                .remove::<(ChildOf, PendingSource)>()
                .insert((
                    Registration,
                    SaveProjectRequest {
                        root: operation.root.clone(),
                        expected: 0,
                        project: source.0.clone(),
                    },
                ));
            continue;
        }
        commands.trigger(OperationCompleted::from_result(
            completed.requester,
            &completed.result,
        ));
        let current = pages.get(target.entity()).is_ok_and(|(page, revision)| {
            ProjectRoute::is_root(&page.url)
                && vmux_ecs::OperationTargetRevisionOps(*captured).accepts(Some(revision.value))
        });
        if current {
            match &completed.result {
                Ok(()) => {
                    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
                    commands
                        .entity(target.entity())
                        .insert(ProjectCatalogTask::spawn(
                            operation.root.clone(),
                            captured.0,
                            wake,
                            registrations.snapshot(&operation.root),
                        ));
                }
                Err(error) => {
                    commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                        target.entity(),
                        &ProjectUiState {
                            view: ProjectView::Error(error.clone()),
                            ..Default::default()
                        },
                    ));
                }
            }
        }
        commands
            .entity(completed.requester)
            .remove::<(PendingProjectOperation, PendingSource)>();
    }
}

fn finish_registrations(
    mut completed: MessageReader<WriteCompleted>,
    pending: Query<(&OperationTarget, &OperationTargetRevision), With<Registration>>,
    pages: Query<(&vmux_ecs::PageMetadata, &ProjectPageRevision)>,
    mut commands: Commands,
) {
    for completed in completed.read() {
        let Ok((target, captured)) = pending.get(completed.requester) else {
            continue;
        };
        if let Err(error) = &completed.result
            && pages.get(target.entity()).is_ok_and(|(page, revision)| {
                ProjectRoute::is_root(&page.url)
                    && vmux_ecs::OperationTargetRevisionOps(*captured).accepts(Some(revision.value))
            })
        {
            commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                target.entity(),
                &ProjectUiState {
                    view: ProjectView::Error(Registrations::localize_error(error.clone())),
                    ..Default::default()
                },
            ));
        }
        commands
            .entity(completed.requester)
            .remove::<(Registration, PendingProjectOperation, DeletionResult)>();
    }
}
