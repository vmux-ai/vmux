use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_ecs::{
    JobWake, OperationCompleted, OperationState, OperationTarget, OperationTargetRevision, TaskPoll,
};
use vmux_git::RepositoryProvisionCompleted;
use vmux_project::ProjectRoute;
use vmux_project::contract::{ProjectCatalogView, ProjectUiState, ProjectView};
use vmux_window::dialog::FolderPickOutcome;

use super::{
    Deletion, DeletionOutcome, ImportDialog, PendingArchive, PendingProjectOperation,
    PendingSource, ProjectCatalogTask, ProjectDeleteTask, ProjectImport, ProjectImportTask,
    ProjectPageCatalog, ProjectPageRevision, ProjectPostSet, ProjectUpdateSet, Registration,
};
use crate::host::project_store::{
    PendingProjectRemoval, PendingProjectSave, ProjectRegistrations, WriteCompleted,
};

pub(super) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                start_imports,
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
    mut completed: PopulatedMessageReader<WriteCompleted>,
    pending: Query<&PendingArchive>,
    mut states: Query<(Entity, &vmux_ecs::PageMetadata, &mut ProjectPageCatalog)>,
    hierarchy: vmux_contract::layout::space::SpaceHierarchy,
    collection_views: Query<&vmux_ecs::CollectionView, With<vmux_contract::layout::space::Space>>,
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
                    view: ProjectView::Error(ProjectRegistrations::localize_error(error.clone())),
                    ..Default::default()
                },
            ));
            continue;
        }
        for (entity, page, mut catalog) in &mut states {
            if !ProjectRoute(&page.url).is_root() {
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
                collection_view: hierarchy
                    .get(entity)
                    .and_then(|space| collection_views.get(space).ok())
                    .copied()
                    .unwrap_or_default(),
            };
            commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                entity, &current,
            ));
        }
    }
}

fn poll_deletes(
    mut tasks: Populated<(Entity, &mut ProjectDeleteTask)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task) in &mut tasks {
        if let Some(result) = poll.poll(&mut task.0) {
            commands
                .entity(entity)
                .remove::<ProjectDeleteTask>()
                .insert(DeletionOutcome(result));
        }
    }
}

fn finish_removals(
    mut completed: PopulatedMessageReader<WriteCompleted>,
    pending: Query<(), With<PendingProjectOperation>>,
    mut commands: Commands,
) {
    for completed in completed.read() {
        if pending.contains(completed.requester) {
            commands.entity(completed.requester).insert(DeletionOutcome(
                completed
                    .result
                    .clone()
                    .map(|_| ())
                    .map_err(ProjectRegistrations::localize_error),
            ));
        }
    }
}

fn finish_deletes(
    pending: Query<
        (
            Entity,
            &PendingProjectOperation,
            Option<&OperationTarget>,
            &OperationTargetRevision,
            &OperationState,
            Option<&DeletionOutcome>,
        ),
        With<Deletion>,
    >,
    pages: Query<(&vmux_ecs::PageMetadata, &ProjectPageRevision)>,
    wake: Option<Res<JobWake>>,
    registrations: Query<vmux_project::RegistrationData, vmux_project::RegistrationFilter>,
    mut commands: Commands,
) {
    for (entity, operation, target, captured, state, result) in &pending {
        let current = if let Some(target) = target
            && pages.get(target.entity()).is_ok_and(|(page, revision)| {
                ProjectRoute(&page.url).is_root()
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
                DeletionOutcome,
                PendingProjectRemoval,
            )>();
            if let Some(webview) = current {
                let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
                commands.entity(webview).insert(ProjectCatalogTask::from((
                    operation.root.clone(),
                    captured.0,
                    wake,
                    ProjectRegistrations(&registrations).snapshot(&operation.root),
                )));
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
                    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
                    commands.entity(webview).insert(ProjectCatalogTask::from((
                        operation.root.clone(),
                        captured.0,
                        wake,
                        ProjectRegistrations(&registrations).snapshot(&operation.root),
                    )));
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
            DeletionOutcome,
        )>();
    }
}

fn start_imports(
    pending: Query<(
        Entity,
        &PendingProjectOperation,
        &OperationTarget,
        &OperationTargetRevision,
        &ImportDialog,
        &OperationState,
    )>,
    dialogs: Query<(&OperationState, Option<&FolderPickOutcome>)>,
    pages: Query<(&vmux_ecs::PageMetadata, &ProjectPageRevision)>,
    wake: Option<Res<JobWake>>,
    registrations: Query<vmux_project::RegistrationData, vmux_project::RegistrationFilter>,
    mut commands: Commands,
) {
    for (entity, operation, target, captured, dialog, state) in &pending {
        let active = matches!(state, OperationState::Pending | OperationState::Running);
        let picked = if active {
            match dialogs.get(dialog.0) {
                Ok((dialog_state, result))
                    if matches!(
                        dialog_state,
                        OperationState::Pending | OperationState::Running
                    ) && result.is_none() =>
                {
                    continue;
                }
                Ok((_, result)) => result.and_then(|picked| picked.0.clone()),
                Err(_) => None,
            }
        } else {
            None
        };
        commands.entity(dialog.0).try_despawn();
        commands.entity(entity).remove::<ImportDialog>();
        let Some(selected) = picked else {
            if active {
                commands.trigger(OperationCompleted::ok(entity));
            }
            if pages.get(target.entity()).is_ok_and(|(page, revision)| {
                ProjectRoute(&page.url).is_root()
                    && vmux_ecs::OperationTargetRevisionOps(*captured).accepts(Some(revision.value))
            }) {
                let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
                commands
                    .entity(target.entity())
                    .insert(ProjectCatalogTask::from((
                        operation.root.clone(),
                        captured.0,
                        wake,
                        ProjectRegistrations(&registrations).snapshot(&operation.root),
                    )));
            }
            commands.entity(entity).remove::<PendingProjectOperation>();
            continue;
        };
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let root = operation.root.clone();
        let task = IoTaskPool::get().spawn(async move {
            let result = ProjectImport(&root).save_selected(&selected).map(Some);
            if let Some(wake) = wake {
                wake.wake();
            }
            result
        });
        commands.entity(entity).insert(ProjectImportTask(task));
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
    registrations: Query<vmux_project::RegistrationData, vmux_project::RegistrationFilter>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, operation, target, captured, mut task, state) in &mut pending {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands
                .entity(entity)
                .remove::<(PendingProjectOperation, ProjectImportTask)>();
            if pages.get(target.entity()).is_ok_and(|(page, revision)| {
                ProjectRoute(&page.url).is_root()
                    && vmux_ecs::OperationTargetRevisionOps(*captured).accepts(Some(revision.value))
            }) {
                let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
                commands
                    .entity(target.entity())
                    .insert(ProjectCatalogTask::from((
                        operation.root.clone(),
                        captured.0,
                        wake,
                        ProjectRegistrations(&registrations).snapshot(&operation.root),
                    )));
            }
            continue;
        }
        let Some(result) = poll.poll(&mut task.0) else {
            continue;
        };
        if let Ok(Some(project)) = &result {
            commands
                .entity(entity)
                .remove::<(ChildOf, ProjectImportTask)>()
                .insert((
                    Registration,
                    PendingProjectSave {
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
            ProjectRoute(&page.url).is_root()
                && vmux_ecs::OperationTargetRevisionOps(*captured).accepts(Some(revision.value))
        });
        if current {
            match result {
                Ok(()) => {
                    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
                    commands
                        .entity(target.entity())
                        .insert(ProjectCatalogTask::from((
                            operation.root.clone(),
                            captured.0,
                            wake,
                            ProjectRegistrations(&registrations).snapshot(&operation.root),
                        )));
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
    mut completed: PopulatedMessageReader<RepositoryProvisionCompleted>,
    pending: Query<(
        &PendingProjectOperation,
        &OperationTarget,
        &OperationTargetRevision,
        &OperationState,
        Option<&PendingSource>,
    )>,
    pages: Query<(&vmux_ecs::PageMetadata, &ProjectPageRevision)>,
    wake: Option<Res<JobWake>>,
    registrations: Query<vmux_project::RegistrationData, vmux_project::RegistrationFilter>,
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
                ProjectRoute(&page.url).is_root()
                    && vmux_ecs::OperationTargetRevisionOps(*captured).accepts(Some(revision.value))
            }) {
                let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
                commands
                    .entity(target.entity())
                    .insert(ProjectCatalogTask::from((
                        operation.root.clone(),
                        captured.0,
                        wake,
                        ProjectRegistrations(&registrations).snapshot(&operation.root),
                    )));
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
                    PendingProjectSave {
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
            ProjectRoute(&page.url).is_root()
                && vmux_ecs::OperationTargetRevisionOps(*captured).accepts(Some(revision.value))
        });
        if current {
            match &completed.result {
                Ok(()) => {
                    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
                    commands
                        .entity(target.entity())
                        .insert(ProjectCatalogTask::from((
                            operation.root.clone(),
                            captured.0,
                            wake,
                            ProjectRegistrations(&registrations).snapshot(&operation.root),
                        )));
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
    mut completed: PopulatedMessageReader<WriteCompleted>,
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
                ProjectRoute(&page.url).is_root()
                    && vmux_ecs::OperationTargetRevisionOps(*captured).accepts(Some(revision.value))
            })
        {
            commands.trigger(vmux_ecs::UiStateWrite::<ProjectUiState>::from_event(
                target.entity(),
                &ProjectUiState {
                    view: ProjectView::Error(ProjectRegistrations::localize_error(error.clone())),
                    ..Default::default()
                },
            ));
        }
        commands.entity(completed.requester).remove::<(
            Registration,
            PendingProjectOperation,
            DeletionOutcome,
        )>();
    }
}
