use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll, Waker};

use bevy::prelude::*;
use bevy::tasks::IoTaskPool;
use vmux_ecs::{JobWake, OperationCompleted, OperationState};
use vmux_git::{RepositoryProvisionCompleted, RepositoryProvisionRequest};
use vmux_window::dialog::{FolderPickResult, NativeDialogSet};

use super::{
    Feedback, FolderTask, PendingCommit, PreparationTask, PreparedSave, SaveDraft, SavePlan,
    SelectedFolder, ValidationTask,
};
use crate::host::project_store::{
    ProjectSaved, Registrations, SaveProjectRequest, StoreSet, WriteCompleted,
};

pub(super) struct PipelinePlugin;

impl Plugin for PipelinePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                prepare,
                finish_picks.after(NativeDialogSet::Collect),
                finish_preparations,
                finish_provisions,
                finish_validations,
            )
                .chain()
                .after(StoreSet::Load)
                .before(StoreSet::Write),
        )
        .add_systems(Update, finish_commits.after(StoreSet::Write));
    }
}

fn prepare(
    drafts: Query<(Entity, &SaveDraft)>,
    registrations: Registrations,
    mut feedback: Feedback,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (entity, draft) in &drafts {
        match registrations.ready(&draft.root) {
            Ok(false) => continue,
            Ok(true) => {}
            Err(error) => {
                feedback.finish(
                    draft.webview,
                    &draft.request.request_id,
                    Err(error.clone()),
                    None,
                );
                commands.entity(entity).remove::<SaveDraft>();
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error),
                });
                continue;
            }
        }
        let current = if let Some(id) = &draft.request.project {
            let revision = registrations
                .get(&draft.root, &id.0)
                .map_or(0, |(_, _, _, revision)| revision.0);
            if revision != draft.request.revision {
                let error = vmux_ui::i18n::translate("project-edit-conflict");
                feedback.finish(
                    draft.webview,
                    &draft.request.request_id,
                    Err(error.clone()),
                    None,
                );
                commands.entity(entity).remove::<SaveDraft>();
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error),
                });
                continue;
            }
            match registrations.resolve(&id.0, &draft.root) {
                Some(Ok(directory)) => Some(directory),
                result => {
                    let error = result
                        .and_then(Result::err)
                        .unwrap_or_else(|| vmux_ui::i18n::translate("error-page-not-found"));
                    feedback.finish(
                        draft.webview,
                        &draft.request.request_id,
                        Err(error.clone()),
                        None,
                    );
                    commands.entity(entity).remove::<SaveDraft>();
                    commands.trigger(OperationCompleted {
                        entity,
                        result: Err(error),
                    });
                    continue;
                }
            }
        } else {
            None
        };
        let root = draft.root.clone();
        let request = draft.request.clone();
        let chosen = draft.selected.clone();
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        let task = IoTaskPool::get().spawn(async move {
            let result = SavePlan::prepare(root, request, chosen, current);
            if let Some(wake) = wake {
                vmux_ecs::JobWakeOps(&wake).wake();
            }
            result
        });
        commands.entity(entity).remove::<SaveDraft>().insert((
            OperationState::Running,
            PreparationTask {
                webview: draft.webview,
                request_id: draft.request.request_id.clone(),
                task,
            },
        ));
    }
}

fn finish_picks(
    tasks: Query<(
        Entity,
        &FolderTask,
        Option<&FolderPickResult>,
        &OperationState,
    )>,
    mut feedback: Feedback,
    mut commands: Commands,
) {
    for (entity, task, result, state) in &tasks {
        let Some(result) = result else {
            if !matches!(state, OperationState::Pending | OperationState::Running) {
                if feedback.matches(task.webview, &task.request_id) {
                    feedback.finish(task.webview, &task.request_id, Ok(None), None);
                }
                commands.entity(entity).despawn();
            }
            continue;
        };
        if !feedback.matches(task.webview, &task.request_id) {
            commands.entity(entity).despawn();
            continue;
        }
        let outcome = match &result.0 {
            Some(folder) => folder
                .canonicalize()
                .map(Some)
                .map_err(|error| error.to_string()),
            None => Ok(None),
        };
        if let Ok(Some(directory)) = &outcome {
            commands.entity(task.webview).insert(SelectedFolder {
                request_id: task.request_id.clone(),
                directory: directory.clone(),
            });
        }
        feedback.finish(task.webview, &task.request_id, outcome, None);
        commands.entity(entity).despawn();
    }
}

fn finish_preparations(
    mut tasks: Query<(Entity, &mut PreparationTask)>,
    mut requests: MessageWriter<RepositoryProvisionRequest>,
    mut feedback: Feedback,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, mut task) in &mut tasks {
        let Poll::Ready(result) = Future::poll(Pin::new(&mut task.task), &mut context) else {
            continue;
        };
        commands.entity(entity).remove::<PreparationTask>();
        match result {
            Ok(mut plan) => {
                if let Some(operation) = plan.provision.take() {
                    requests.write(RepositoryProvisionRequest {
                        requester: entity,
                        operation,
                    });
                    commands.entity(entity).insert(PreparedSave {
                        plan,
                        webview: task.webview,
                    });
                } else {
                    let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
                    let work = IoTaskPool::get().spawn(async move {
                        let result = plan.validate();
                        if let Some(wake) = wake {
                            vmux_ecs::JobWakeOps(&wake).wake();
                        }
                        result
                    });
                    commands.entity(entity).insert(ValidationTask {
                        webview: task.webview,
                        request_id: task.request_id.clone(),
                        task: work,
                    });
                }
            }
            Err(error) => {
                feedback.finish(task.webview, &task.request_id, Err(error.clone()), None);
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error),
                });
            }
        }
    }
}

fn finish_provisions(
    mut completed: MessageReader<RepositoryProvisionCompleted>,
    prepared: Query<&PreparedSave>,
    mut feedback: Feedback,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for completed in completed.read() {
        let Ok(prepared) = prepared.get(completed.requester) else {
            continue;
        };
        let webview = prepared.webview;
        let request_id = prepared.plan.request.request_id.clone();
        if let Err(error) = &completed.result {
            feedback.finish(webview, &request_id, Err(error.clone()), None);
            commands
                .entity(completed.requester)
                .remove::<PreparedSave>();
            commands.trigger(OperationCompleted {
                entity: completed.requester,
                result: Err(error.clone()),
            });
            continue;
        }
        let plan = prepared.plan.clone();
        let wake = vmux_ecs::JobWakeOps::optional_waker(wake.as_deref());
        let task = IoTaskPool::get().spawn(async move {
            let result = plan.validate();
            if let Some(wake) = wake {
                vmux_ecs::JobWakeOps(&wake).wake();
            }
            result
        });
        commands
            .entity(completed.requester)
            .remove::<PreparedSave>()
            .insert(ValidationTask {
                webview,
                request_id,
                task,
            });
    }
}

fn finish_validations(
    mut tasks: Query<(Entity, &mut ValidationTask)>,
    mut feedback: Feedback,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let waker = wake.as_ref().map_or(Waker::noop(), |wake| &wake.0);
    let mut context = Context::from_waker(waker);
    for (entity, mut task) in &mut tasks {
        let Poll::Ready(result) = Future::poll(Pin::new(&mut task.task), &mut context) else {
            continue;
        };
        commands.entity(entity).remove::<ValidationTask>();
        match result {
            Ok(plan) => {
                commands.entity(entity).insert((
                    SaveProjectRequest {
                        root: plan.root.clone(),
                        expected: plan.request.revision,
                        project: ProjectSaved {
                            root: plan.root,
                            id: plan.id,
                            directory: plan.directory,
                            name: plan.request.name.trim().to_string(),
                            repository: plan.repository,
                            revision: 0,
                        },
                    },
                    PendingCommit {
                        webview: task.webview,
                        request_id: task.request_id.clone(),
                    },
                ));
            }
            Err(error) => {
                feedback.finish(task.webview, &task.request_id, Err(error.clone()), None);
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error),
                });
            }
        }
    }
}

fn finish_commits(
    mut completed: MessageReader<WriteCompleted>,
    pending: Query<&PendingCommit>,
    mut feedback: Feedback,
    mut commands: Commands,
) {
    for completed in completed.read() {
        let Ok(task) = pending.get(completed.requester) else {
            continue;
        };
        let saved = completed.result.as_ref().ok().cloned().flatten();
        feedback.finish(
            task.webview,
            &task.request_id,
            completed
                .result
                .clone()
                .map(|_| None)
                .map_err(Registrations::localize_error),
            saved,
        );
        commands
            .entity(completed.requester)
            .remove::<PendingCommit>();
        commands.trigger(OperationCompleted {
            entity: completed.requester,
            result: completed
                .result
                .clone()
                .map(|_| ())
                .map_err(Registrations::localize_error),
        });
    }
}
