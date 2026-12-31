use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_contract::layout::space::{Space, SpaceHierarchy};
use vmux_ecs::{
    CollectionView, JobWake, OperationCompleted, OperationState, OperationTarget,
    OperationTargetRevision, PageMetadata, TaskPoll, UiStateWrite,
};
use vmux_git::RepositoryProvisionCompleted;
use vmux_project::contract::{ProjectCatalogView, ProjectUiState, ProjectView};
use vmux_project::{ProjectRoute, RegistrationData, RegistrationFilter};
use vmux_window::dialog::FolderPickOutcome;

use super::{
    Deletion, DeletionOutcome, ImportDialog, PendingArchive, PendingProjectOperation,
    PendingSource, ProjectCatalogTask, ProjectDeleteTask, ProjectImport, ProjectImportTask,
    ProjectPageCatalog, ProjectPageRevision, ProjectPostSet, ProjectUpdateSet, Registration,
};
use crate::host::project_store::{
    PendingProjectRemoval, PendingProjectSave, ProjectErrorFormatter, ProjectRegistrations,
    ProjectSaved, ProjectSnapshotFn, ProjectStorePlugin, WriteCompleted,
};

#[vmux_ecs::system_set]
enum LifecycleStage {
    Import,
    Register,
    Finish,
}

pub(super) struct LifecyclePlugin;

impl Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                LifecycleStage::Import,
                LifecycleStage::Register,
                LifecycleStage::Finish,
            )
                .chain()
                .in_set(ProjectUpdateSet::Operations),
        )
        .add_systems(
            Update,
            (
                (start_imports, finish_imports)
                    .chain()
                    .in_set(LifecycleStage::Import),
                (finish_registrations, poll_deletes)
                    .chain()
                    .in_set(LifecycleStage::Register),
                (finish_removals, finish_archives, finish_deletes)
                    .chain()
                    .in_set(LifecycleStage::Finish),
            ),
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
    mut states: Query<(Entity, &PageMetadata, &mut ProjectPageCatalog)>,
    hierarchy: SpaceHierarchy,
    collection_views: Query<&CollectionView, With<Space>>,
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
            let msg = ProjectErrorFormatter::from(ProjectStorePlugin)(error.clone());
            let state = ProjectUiState {
                view: ProjectView::Error(msg),
                ..Default::default()
            };
            commands.trigger(UiStateWrite::<ProjectUiState>::from_event(
                request.webview,
                &state,
            ));
            continue;
        }
        for (entity, page, mut catalog) in &mut states {
            if !<&str>::try_from(ProjectRoute(&page.url))
                .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
            {
                continue;
            }
            let Some(entry) = catalog.entries.iter_mut().find(|e| e.url == request.url) else {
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
            commands.trigger(UiStateWrite::<ProjectUiState>::from_event(entity, &current));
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
    let fmt = ProjectErrorFormatter::from(ProjectStorePlugin);
    for completed in completed.read() {
        if pending.contains(completed.requester) {
            let outcome = completed.result.clone().map(|_| ()).map_err(fmt);
            commands
                .entity(completed.requester)
                .insert(DeletionOutcome(outcome));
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
    pages: Query<(&PageMetadata, &ProjectPageRevision)>,
    wake: Option<Res<JobWake>>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut commands: Commands,
) {
    let snapshot = ProjectSnapshotFn::from(ProjectRegistrations(&registrations));
    let waker = wake.as_deref().map(|w| w.0.clone());
    for (entity, operation, target, captured, state, result) in &pending {
        let current = target
            .filter(|target| {
                pages.get(target.entity()).is_ok_and(|(page, revision)| {
                    <&str>::try_from(ProjectRoute(&page.url))
                        .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
                        && captured.0 == revision.value
                })
            })
            .map(OperationTarget::entity);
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
                let task = ProjectCatalogTask::from((
                    operation.root.clone(),
                    captured.0,
                    waker.clone(),
                    snapshot(&operation.root),
                ));
                commands.entity(webview).insert(task);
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
                    let task = ProjectCatalogTask::from((
                        operation.root.clone(),
                        captured.0,
                        waker.clone(),
                        snapshot(&operation.root),
                    ));
                    commands.entity(webview).insert(task);
                }
                Err(error) => {
                    let state = ProjectUiState {
                        view: ProjectView::Error(error.clone()),
                        ..Default::default()
                    };
                    commands.trigger(UiStateWrite::<ProjectUiState>::from_event(webview, &state));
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
    pages: Query<(&PageMetadata, &ProjectPageRevision)>,
    wake: Option<Res<JobWake>>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut commands: Commands,
) {
    let snapshot = ProjectSnapshotFn::from(ProjectRegistrations(&registrations));
    for (entity, operation, target, captured, dialog, state) in &pending {
        let active = matches!(state, OperationState::Pending | OperationState::Running);
        let picked = if !active {
            None
        } else {
            match dialogs.get(dialog.0) {
                Ok((OperationState::Pending | OperationState::Running, None)) => continue,
                Ok((_, result)) => result.and_then(|picked| picked.0.clone()),
                Err(_) => None,
            }
        };
        commands.entity(dialog.0).try_despawn();
        commands.entity(entity).remove::<ImportDialog>();
        let Some(selected) = picked else {
            if active {
                commands.trigger(OperationCompleted::ok(entity));
            }
            let wv = target.entity();
            if pages.get(wv).is_ok_and(|(page, rev)| {
                <&str>::try_from(ProjectRoute(&page.url))
                    .is_ok_and(|t| t.trim_end_matches('/').is_empty())
                    && captured.0 == rev.value
            }) {
                let task = ProjectCatalogTask::from((
                    operation.root.clone(),
                    captured.0,
                    wake.as_deref().map(|w| w.0.clone()),
                    snapshot(&operation.root),
                ));
                commands.entity(wv).insert(task);
            }
            commands.entity(entity).remove::<PendingProjectOperation>();
            continue;
        };
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let root = operation.root.clone();
        let task = IoTaskPool::get().spawn(async move {
            let result = ProjectSaved::try_from(ProjectImport {
                root: &root,
                selected: &selected,
            })
            .map(Some);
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
    pages: Query<(&PageMetadata, &ProjectPageRevision)>,
    wake: Option<Res<JobWake>>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    let snapshot = ProjectSnapshotFn::from(ProjectRegistrations(&registrations));
    let waker = wake.as_deref().map(|w| w.0.clone());
    let is_current = |target: Entity, rev: u64| {
        pages.get(target).is_ok_and(|(page, revision)| {
            <&str>::try_from(ProjectRoute(&page.url))
                .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
                && rev == revision.value
        })
    };
    for (entity, operation, target, captured, mut task, state) in &mut pending {
        let wv = target.entity();
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands
                .entity(entity)
                .remove::<(PendingProjectOperation, ProjectImportTask)>();
            if is_current(wv, captured.0) {
                let root = operation.root.clone();
                let snap = snapshot(&root);
                commands.entity(wv).insert(ProjectCatalogTask::from((
                    root,
                    captured.0,
                    waker.clone(),
                    snap,
                )));
            }
            continue;
        }
        let Some(result) = poll.poll(&mut task.0) else {
            continue;
        };
        if let Ok(Some(project)) = &result {
            let save = PendingProjectSave {
                root: operation.root.clone(),
                expected: 0,
                project: project.clone(),
            };
            commands
                .entity(entity)
                .remove::<(ChildOf, ProjectImportTask)>()
                .insert((Registration, save));
            continue;
        }
        let result = result.map(|_| ());
        commands.trigger(OperationCompleted::from_result(entity, &result));
        if is_current(wv, captured.0) {
            match result {
                Ok(()) => {
                    let root = operation.root.clone();
                    let snap = snapshot(&root);
                    commands.entity(wv).insert(ProjectCatalogTask::from((
                        root,
                        captured.0,
                        waker.clone(),
                        snap,
                    )));
                }
                Err(error) => {
                    let state = ProjectUiState {
                        view: ProjectView::Error(error),
                        ..Default::default()
                    };
                    commands.trigger(UiStateWrite::<ProjectUiState>::from_event(wv, &state));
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
    pages: Query<(&PageMetadata, &ProjectPageRevision)>,
    wake: Option<Res<JobWake>>,
    registrations: Query<RegistrationData, RegistrationFilter>,
    mut commands: Commands,
) {
    let snapshot = ProjectSnapshotFn::from(ProjectRegistrations(&registrations));
    let waker = wake.as_deref().map(|w| w.0.clone());
    let is_current = |target: Entity, rev: u64| {
        pages.get(target).is_ok_and(|(page, revision)| {
            <&str>::try_from(ProjectRoute(&page.url))
                .is_ok_and(|tail| tail.trim_end_matches('/').is_empty())
                && rev == revision.value
        })
    };
    for completed in completed.read() {
        let Ok((operation, target, captured, state, source)) = pending.get(completed.requester)
        else {
            continue;
        };
        let wv = target.entity();
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            commands
                .entity(completed.requester)
                .remove::<PendingProjectOperation>();
            if is_current(wv, captured.0) {
                let c = ProjectCatalogTask::from((
                    operation.root.clone(),
                    captured.0,
                    waker.clone(),
                    snapshot(&operation.root),
                ));
                commands.entity(wv).insert(c);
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
        if is_current(wv, captured.0) {
            match &completed.result {
                Ok(()) => {
                    let c = ProjectCatalogTask::from((
                        operation.root.clone(),
                        captured.0,
                        waker.clone(),
                        snapshot(&operation.root),
                    ));
                    commands.entity(wv).insert(c);
                }
                Err(error) => {
                    let state = ProjectUiState {
                        view: ProjectView::Error(error.clone()),
                        ..Default::default()
                    };
                    commands.trigger(UiStateWrite::<ProjectUiState>::from_event(wv, &state));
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
    pages: Query<(&PageMetadata, &ProjectPageRevision)>,
    mut commands: Commands,
) {
    let fmt = ProjectErrorFormatter::from(ProjectStorePlugin);
    for completed in completed.read() {
        let Ok((target, captured)) = pending.get(completed.requester) else {
            continue;
        };
        let wv = target.entity();
        if let Err(error) = &completed.result
            && pages.get(wv).is_ok_and(|(page, rev)| {
                <&str>::try_from(ProjectRoute(&page.url))
                    .is_ok_and(|t| t.trim_end_matches('/').is_empty())
                    && captured.0 == rev.value
            })
        {
            let state = ProjectUiState {
                view: ProjectView::Error(fmt(error.clone())),
                ..Default::default()
            };
            commands.trigger(UiStateWrite::<ProjectUiState>::from_event(wv, &state));
        }
        commands.entity(completed.requester).remove::<(
            Registration,
            PendingProjectOperation,
            DeletionOutcome,
        )>();
    }
}
