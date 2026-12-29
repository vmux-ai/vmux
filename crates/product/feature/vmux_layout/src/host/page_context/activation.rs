use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, OperationError, OperationState, OperationTarget, OperationTargetRevision};

use crate::tab::TabWorktree;
use crate::worktree::{
    CheckoutFailed, CheckoutPrepared, CommitCheckout, PreparedCheckout, TabWorktreeReady,
};
use vmux_git::worktree::io::{
    BlockingResultData, BlockingResultFilter, CanonicalizeOutcome, IdentifyOutcome, InspectOutcome,
    RunCommandOutcome,
};

use super::state::{
    CheckoutWork, ErrorObserved, ExecutionDirectory, FailResolution, GitDirectory, MainProject,
    ObservedBranch, ProjectActivation, ProjectActivationContext, ProjectActivationOutcome,
    RepositoryRoot, ResolutionError, ResolutionProgress, ResolutionWork, ResolvePhase,
    ResolvedBase, ResolvedWorkspace, TargetCheckout,
};
use super::{ActivationStep, PendingWorkspaceSelection};

pub(super) struct ActivationPlugin;

impl Plugin for ActivationPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                FinishPhase::Resolve,
                FinishPhase::Apply,
                FinishPhase::Finalize,
            )
                .chain()
                .in_set(ActivationStep::Finish),
        )
        .add_systems(
            Update,
            (selection_ready, checkout_prepared)
                .chain()
                .in_set(FinishPhase::Resolve),
        )
        .add_systems(
            Update,
            (apply_selection, commit_selection)
                .chain()
                .in_set(FinishPhase::Apply),
        )
        .add_systems(
            Update,
            (finish_selection, cancel_drained)
                .chain()
                .in_set(FinishPhase::Finalize),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum FinishPhase {
    Resolve,
    Apply,
    Finalize,
}

fn selection_ready(
    operations: Populated<
        (
            Entity,
            &TargetCheckout,
            &GitDirectory,
            &ExecutionDirectory,
            &MainProject,
            &RepositoryRoot,
            &ObservedBranch,
            Option<&ResolvedBase>,
            &ResolutionProgress,
        ),
        Without<ResolvedWorkspace>,
    >,
    mut commands: Commands,
) {
    for (operation, checkout, git, directory, project, repository, branch, base, progress) in
        &operations
    {
        if progress.0 != ResolvePhase::Ready {
            continue;
        }
        let project = project.0.to_string_lossy().into_owned();
        let worktree = if git.0 != checkout.0.common_dir {
            let metadata = TabWorktree {
                repo_root: repository.0.to_string_lossy().into_owned(),
                checkout_dir: checkout.0.root.to_string_lossy().into_owned(),
                branch: branch.0.clone(),
                base_ref: base.map_or_else(String::new, |base| base.0.clone()),
            };
            let ready = match TabWorktreeReady::new(&directory.0, &project, &metadata, &checkout.0)
            {
                Ok(ready) => ready,
                Err(error) => {
                    commands.queue(FailResolution {
                        operation,
                        job: None,
                        error: error.to_string(),
                    });
                    continue;
                }
            };
            Some((metadata, ready))
        } else {
            None
        };
        commands.entity(operation).insert(ResolvedWorkspace {
            startup_dir: directory.0.to_string_lossy().into_owned(),
            project_dir: project,
            branch: branch.0.clone(),
            worktree,
        });
    }
}

fn checkout_prepared(
    mut prepared: MessageReader<CheckoutPrepared>,
    mut failed: MessageReader<CheckoutFailed>,
    operations: Query<(Entity, &CheckoutWork, &Cwd, &ResolutionProgress)>,
    checkouts: Query<&PreparedCheckout>,
    mut commands: Commands,
) {
    for prepared in prepared.read() {
        let Ok(checkout) = checkouts.get(prepared.operation) else {
            continue;
        };
        for (operation, child, project, progress) in &operations {
            if child.0 != prepared.operation || progress.0 != ResolvePhase::AwaitCheckout {
                continue;
            }
            let activation = &checkout.activation;
            commands.entity(operation).insert((
                ResolvedWorkspace {
                    startup_dir: activation.execution_dir.to_string_lossy().into_owned(),
                    project_dir: project.0.to_string_lossy().into_owned(),
                    branch: activation.metadata.branch.clone(),
                    worktree: Some((activation.metadata.clone(), activation.ready.clone())),
                },
                ResolutionProgress(ResolvePhase::Ready),
            ));
        }
    }
    for failure in failed.read() {
        for (operation, child, _, progress) in &operations {
            if child.0 == failure.operation
                && matches!(
                    progress.0,
                    ResolvePhase::AwaitCheckout | ResolvePhase::Committing
                )
            {
                commands.queue(FailResolution {
                    operation,
                    job: None,
                    error: failure.error.clone(),
                });
            }
        }
    }
}

fn apply_selection(
    operations: Populated<(
        Entity,
        &OperationTarget,
        &ResolvedWorkspace,
        &ResolutionProgress,
    )>,
    mut context: ProjectActivationContext,
) {
    for (operation, target, selection, progress) in &operations {
        if progress.0 != ResolvePhase::Ready {
            continue;
        }
        match context.apply(selection.clone(), target.entity()) {
            Ok(_) => {
                context
                    .commands
                    .entity(operation)
                    .insert(ResolutionProgress(ResolvePhase::Applied));
            }
            Err(error) => {
                context.commands.entity(operation).insert((
                    ResolutionError(error),
                    ResolutionProgress(ResolvePhase::Failed),
                ));
            }
        }
    }
}

fn commit_selection(
    operations: Populated<(
        Entity,
        &OperationTarget,
        &OperationTargetRevision,
        Option<&CheckoutWork>,
        &ResolutionProgress,
    )>,
    mut commits: MessageWriter<CommitCheckout>,
    mut commands: Commands,
) {
    for (operation, target, revision, checkout, progress) in &operations {
        if progress.0 != ResolvePhase::Applied {
            continue;
        }
        if let Some(checkout) = checkout {
            commits.write(CommitCheckout {
                operation: checkout.0,
                target: target.entity(),
                revision: revision.0,
            });
            commands
                .entity(operation)
                .insert(ResolutionProgress(ResolvePhase::Committing));
        }
    }
}

fn finish_selection(
    operations: Populated<(
        Entity,
        Option<&OperationTarget>,
        &ProjectActivation,
        &ResolutionProgress,
        Option<&CheckoutWork>,
        Option<&ResolvedWorkspace>,
        Option<&ResolutionError>,
        Has<ErrorObserved>,
    )>,
    states: Query<&OperationState>,
    mut context: ProjectActivationContext,
) {
    for (operation, target, activation, progress, checkout, selected, error, observed) in
        &operations
    {
        let result = match progress.0 {
            ResolvePhase::Applied if checkout.is_none() => selected
                .map(|selection| Ok((selection.startup_dir.clone(), selection.branch.clone()))),
            ResolvePhase::Committing => match checkout
                .and_then(|checkout| states.get(checkout.0).ok())
            {
                Some(OperationState::Succeeded) => selected
                    .map(|selection| Ok((selection.startup_dir.clone(), selection.branch.clone()))),
                Some(OperationState::Canceled) => {
                    context
                        .commands
                        .entity(operation)
                        .insert(ResolutionProgress(ResolvePhase::CancelDrain));
                    continue;
                }
                _ => None,
            },
            ResolvePhase::Failed if !observed => {
                context.commands.entity(operation).insert(ErrorObserved);
                continue;
            }
            ResolvePhase::Failed => {
                let error = error
                    .map(|error| error.0.trim())
                    .filter(|error| !error.is_empty())
                    .unwrap_or("Git workspace operation failed");
                Some(Err(error.to_string()))
            }
            _ => None,
        };
        let Some(result) = result else {
            continue;
        };
        let state = if result.is_ok() {
            OperationState::Succeeded
        } else {
            OperationState::Failed
        };
        context
            .commands
            .entity(operation)
            .insert(state)
            .remove::<(ProjectActivation, ResolutionProgress)>();
        if let Err(error) = &result
            && let Ok(error) = OperationError::new(error.clone())
        {
            context.commands.entity(operation).insert(error);
        }
        if let Some(target) = target {
            context
                .commands
                .entity(target.entity())
                .remove::<PendingWorkspaceSelection>();
        }
        context.publish(
            ProjectActivationOutcome::from_result(activation.branch.clone(), result),
            activation.webview,
            target.map(|target| target.entity()),
        );
    }
}

fn cancel_drained(
    operations: Populated<(
        Entity,
        Option<&OperationTarget>,
        &OperationTargetRevision,
        &ResolutionProgress,
        Option<&ResolutionWork>,
        Option<&CheckoutWork>,
    )>,
    canonical: Query<
        BlockingResultData<CanonicalizeOutcome>,
        BlockingResultFilter<CanonicalizeOutcome>,
    >,
    inspect: Query<BlockingResultData<InspectOutcome>, BlockingResultFilter<InspectOutcome>>,
    identity: Query<BlockingResultData<IdentifyOutcome>, BlockingResultFilter<IdentifyOutcome>>,
    git: Query<BlockingResultData<RunCommandOutcome>, BlockingResultFilter<RunCommandOutcome>>,
    states: Query<&OperationState>,
    pending: Query<&PendingWorkspaceSelection>,
    mut commands: Commands,
) {
    for (operation, target, revision, progress, job, checkout) in &operations {
        if progress.0 != ResolvePhase::CancelDrain {
            continue;
        }
        if let Some(job) = job {
            if !canonical.contains(job.0)
                && !inspect.contains(job.0)
                && !identity.contains(job.0)
                && !git.contains(job.0)
            {
                continue;
            }
            commands.entity(job.0).try_despawn();
        }
        if let Some(checkout) = checkout
            && !states.get(checkout.0).is_ok_and(|state| {
                matches!(
                    state,
                    OperationState::Succeeded | OperationState::Failed | OperationState::Canceled
                )
            })
        {
            continue;
        }
        if let Some(target) = target
            && pending
                .get(target.entity())
                .is_ok_and(|current| current.revision == revision.0)
        {
            commands
                .entity(target.entity())
                .remove::<PendingWorkspaceSelection>();
        }
        commands
            .entity(operation)
            .remove::<(ProjectActivation, ResolutionProgress, ResolutionWork)>()
            .insert(OperationState::Canceled);
    }
}
