use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::git_url::IsGitPageUrl;
use vmux_ecs::{
    Cwd, OperationError, OperationState, OperationTarget, OperationTargetRevision, PageMetadata,
    UiStateWrite,
};
use vmux_git::state::{RepositoryUiState, WorkspaceChanged};
use vmux_git::worktree::io::{
    BlockingResultData, BlockingResultFilter, CanonicalizeOutcome, IdentifyOutcome, InspectOutcome,
    RunCommandOutcome,
};

use crate::presentation::Retiring;
use crate::tab::{Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable};
use crate::worktree::{
    CheckoutFailed, CheckoutPrepared, CommitCheckout, GeneratedTabName, PreparedCheckout,
    TabWorktreeReady,
};

use super::state::{
    CheckoutWork, ErrorObserved, ExecutionDirectory, FailResolution, GitDirectory, MainProject,
    ObservedBranch, ProjectActivation, ProjectActivationOutcome, RepositoryRoot, ResolutionError,
    ResolutionProgress, ResolutionWork, ResolvePhase, ResolvedBase, ResolvedWorkspace,
    TargetCheckout,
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
            let ready = match TabWorktreeReady::try_from((
                directory.0.as_path(),
                project.as_str(),
                &metadata,
                &checkout.0,
            )) {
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
    mut tabs: Query<&mut Tab, Without<Retiring>>,
    mut commands: Commands,
) {
    for (operation, target, selection, progress) in &operations {
        if progress.0 != ResolvePhase::Ready {
            continue;
        }
        let tab_entity = target.entity();
        let Ok(mut tab) = tabs.get_mut(tab_entity) else {
            commands.entity(operation).insert((
                ResolutionError("target tab is unavailable".to_string()),
                ResolutionProgress(ResolvePhase::Failed),
            ));
            continue;
        };
        tab.startup_dir = Some(selection.startup_dir.clone());
        if GeneratedTabName::from(tab.name.as_str()).0
            && let Some(name) = Path::new(&selection.project_dir)
                .file_name()
                .and_then(|name| name.to_str())
            && !name.is_empty()
        {
            tab.name = name.to_string();
        }
        let mut entity = commands.entity(tab_entity);
        entity.insert((
            TabWorkspace {
                project_dir: selection.project_dir.clone(),
            },
            TabDirDecided,
        ));
        match selection.worktree.clone() {
            Some((metadata, ready)) => {
                entity
                    .insert((metadata, ready))
                    .remove::<TabWorktreeUnavailable>();
            }
            None => {
                entity.remove::<(TabWorktree, TabWorktreeReady, TabWorktreeUnavailable)>();
            }
        }
        commands
            .entity(operation)
            .insert(ResolutionProgress(ResolvePhase::Applied));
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
    child_of: Query<&ChildOf>,
    pages: Query<(Entity, &PageMetadata)>,
    mut commands: Commands,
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
                    commands
                        .entity(operation)
                        .insert(ResolutionProgress(ResolvePhase::CancelDrain));
                    continue;
                }
                _ => None,
            },
            ResolvePhase::Failed if !observed => {
                commands.entity(operation).insert(ErrorObserved);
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
        commands
            .entity(operation)
            .insert(state)
            .remove::<(ProjectActivation, ResolutionProgress)>();
        if let Err(error) = &result
            && let Ok(error) = OperationError::try_from(error.clone())
        {
            commands.entity(operation).insert(error);
        }
        if let Some(target) = target {
            commands
                .entity(target.entity())
                .remove::<PendingWorkspaceSelection>();
        }
        let outcome = ProjectActivationOutcome::from((activation.branch.clone(), result));
        let event = WorkspaceChanged {
            path: outcome.path,
            branch: outcome.branch,
            error: outcome.error,
        };
        let Some(tab) = target.map(|target| target.entity()) else {
            commands.trigger(UiStateWrite::<RepositoryUiState>::from_event(
                activation.webview,
                &event,
            ));
            continue;
        };
        for (page, metadata) in &pages {
            if !IsGitPageUrl::from(metadata.url.as_str()).0 {
                continue;
            }
            let mut current = page;
            loop {
                if current == tab {
                    commands.trigger(UiStateWrite::<RepositoryUiState>::from_event(page, &event));
                    break;
                }
                let Ok(parent) = child_of.get(current) else {
                    break;
                };
                current = parent.parent();
            }
        }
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
