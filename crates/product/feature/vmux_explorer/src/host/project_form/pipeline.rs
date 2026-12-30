use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_tasks::IoTaskPool;
use vmux_ecs::{JobWake, OperationCompleted, OperationState, TaskPoll};
use vmux_git::{RepositoryProvisionCompleted, RepositoryProvisionRequest};
use vmux_window::dialog::{FolderPickOutcome, NativeDialogSet};

use super::{
    FinishFormFeedback, FolderTask, PendingCommit, PreparationTask, PreparedSave,
    ProjectFormSession, SaveDraft, SavePlan, SelectedFolder, ValidationTask,
};
use crate::host::project_store::{
    PendingProjectSave, ProjectRegistrations, ProjectSaved, StoreSet, WriteCompleted,
};

pub(super) struct PipelinePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum PipelinePhase {
    Intake,
    Finish,
}

impl Plugin for PipelinePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (PipelinePhase::Intake, PipelinePhase::Finish)
                .chain()
                .after(StoreSet::Load)
                .before(StoreSet::Write),
        )
        .add_systems(
            Update,
            (prepare, finish_picks.after(NativeDialogSet::Collect))
                .chain()
                .in_set(PipelinePhase::Intake),
        )
        .add_systems(
            Update,
            (finish_preparations, finish_provisions, finish_validations)
                .chain()
                .in_set(PipelinePhase::Finish),
        )
        .add_systems(Update, finish_commits.after(StoreSet::Write));
    }
}

fn prepare(
    drafts: Query<(Entity, &SaveDraft)>,
    registrations: Query<vmux_project::RegistrationData, vmux_project::RegistrationFilter>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let registrations = ProjectRegistrations(&registrations);
    for (entity, draft) in &drafts {
        match registrations.ready(&draft.root) {
            Ok(false) => continue,
            Ok(true) => {}
            Err(error) => {
                commands.queue(FinishFormFeedback {
                    webview: draft.webview,
                    request_id: draft.request.request_id.clone(),
                    result: Err(error.clone()),
                    saved: None,
                });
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
                .map_or(0, |record| record.revision);
            if revision != draft.request.revision {
                let error = vmux_i18n::translate("project-edit-conflict");
                commands.queue(FinishFormFeedback {
                    webview: draft.webview,
                    request_id: draft.request.request_id.clone(),
                    result: Err(error.clone()),
                    saved: None,
                });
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
                        .unwrap_or_else(|| vmux_i18n::translate("error-page-not-found"));
                    commands.queue(FinishFormFeedback {
                        webview: draft.webview,
                        request_id: draft.request.request_id.clone(),
                        result: Err(error.clone()),
                        saved: None,
                    });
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
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = IoTaskPool::get().spawn(async move {
            let result = SavePlan::prepare(root, request, chosen, current);
            if let Some(wake) = wake {
                wake.wake();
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
        Option<&FolderPickOutcome>,
        &OperationState,
    )>,
    sessions: Query<&ProjectFormSession>,
    mut commands: Commands,
) {
    for (entity, task, result, state) in &tasks {
        let matches = sessions
            .get(task.webview)
            .is_ok_and(|session| session.state.request_id == task.request_id);
        let Some(result) = result else {
            if !matches!(state, OperationState::Pending | OperationState::Running) {
                if matches {
                    commands.queue(FinishFormFeedback {
                        webview: task.webview,
                        request_id: task.request_id.clone(),
                        result: Ok(None),
                        saved: None,
                    });
                }
                commands.entity(entity).despawn();
            }
            continue;
        };
        if !matches {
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
        commands.queue(FinishFormFeedback {
            webview: task.webview,
            request_id: task.request_id.clone(),
            result: outcome,
            saved: None,
        });
        commands.entity(entity).despawn();
    }
}

fn finish_preparations(
    mut tasks: Query<(Entity, &mut PreparationTask)>,
    mut requests: MessageWriter<RepositoryProvisionRequest>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task) in &mut tasks {
        let Some(result) = poll.poll(&mut task.task) else {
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
                    let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
                    let work = IoTaskPool::get().spawn(async move {
                        let result = plan.validate();
                        if let Some(wake) = wake {
                            wake.wake();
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
                commands.queue(FinishFormFeedback {
                    webview: task.webview,
                    request_id: task.request_id.clone(),
                    result: Err(error.clone()),
                    saved: None,
                });
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error),
                });
            }
        }
    }
}

fn finish_provisions(
    mut completed: PopulatedMessageReader<RepositoryProvisionCompleted>,
    prepared: Query<&PreparedSave>,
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
            commands.queue(FinishFormFeedback {
                webview,
                request_id,
                result: Err(error.clone()),
                saved: None,
            });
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
        let wake = wake.as_deref().map(|wake: &JobWake| wake.0.clone());
        let task = IoTaskPool::get().spawn(async move {
            let result = plan.validate();
            if let Some(wake) = wake {
                wake.wake();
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
    mut tasks: Populated<(Entity, &mut ValidationTask)>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    let poll = TaskPoll(wake.as_deref());
    for (entity, mut task) in &mut tasks {
        let Some(result) = poll.poll(&mut task.task) else {
            continue;
        };
        commands.entity(entity).remove::<ValidationTask>();
        match result {
            Ok(plan) => {
                commands.entity(entity).insert((
                    PendingProjectSave {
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
                commands.queue(FinishFormFeedback {
                    webview: task.webview,
                    request_id: task.request_id.clone(),
                    result: Err(error.clone()),
                    saved: None,
                });
                commands.trigger(OperationCompleted {
                    entity,
                    result: Err(error),
                });
            }
        }
    }
}

fn finish_commits(
    mut completed: PopulatedMessageReader<WriteCompleted>,
    pending: Query<&PendingCommit>,
    mut commands: Commands,
) {
    for completed in completed.read() {
        let Ok(task) = pending.get(completed.requester) else {
            continue;
        };
        let saved = completed.result.as_ref().ok().cloned().flatten();
        commands.queue(FinishFormFeedback {
            webview: task.webview,
            request_id: task.request_id.clone(),
            result: completed
                .result
                .clone()
                .map(|_| None)
                .map_err(ProjectRegistrations::localize_error),
            saved,
        });
        commands
            .entity(completed.requester)
            .remove::<PendingCommit>();
        commands.trigger(OperationCompleted {
            entity: completed.requester,
            result: completed
                .result
                .clone()
                .map(|_| ())
                .map_err(ProjectRegistrations::localize_error),
        });
    }
}
