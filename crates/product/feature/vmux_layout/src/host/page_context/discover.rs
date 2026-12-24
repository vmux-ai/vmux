use std::path::PathBuf;

use bevy::prelude::*;
use vmux_ecs::{Cwd, OperationBundle, OperationTarget, OperationTargetRevision};

use crate::host::checkout::{
    BlockingResultData, BlockingResultFilter, Canonicalize, CanonicalizeOutcome, Identify,
    IdentifyOutcome, Inspect, InspectOutcome,
};
use crate::presentation::Retiring;
use crate::tab::Tab;
use crate::worktree::{CancelCheckout, ManagedWorktreeRoot, SelectBranchCheckout};

use super::state::{
    CheckoutWork, ProjectActivation, ResolutionEffects, ResolutionProgress, ResolutionWork,
    ResolvePhase, ResolvedWorkspace, TargetCheckout, TargetDirectory,
};
use super::{ActivationStep, PendingWorkspaceSelection};

pub(super) struct DiscoverPlugin;

impl Plugin for DiscoverPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                retire,
                canonical_project,
                validate_project,
                choose_checkout,
                canonical_checkout,
                checkout_info,
            )
                .chain()
                .in_set(ActivationStep::Discover),
        );
    }
}

fn retire(
    pending: Query<&PendingWorkspaceSelection>,
    tabs: Query<(), (With<Tab>, Without<Retiring>)>,
    operations: Query<
        (
            Entity,
            Option<&OperationTarget>,
            &OperationTargetRevision,
            &ResolutionProgress,
            Option<&CheckoutWork>,
        ),
        With<ProjectActivation>,
    >,
    mut cancels: MessageWriter<CancelCheckout>,
    mut commands: Commands,
) {
    for (operation, target, revision, progress, checkout) in &operations {
        if progress.0 == ResolvePhase::CancelDrain {
            continue;
        }
        if target.is_some_and(|target| {
            tabs.contains(target.entity())
                && pending
                    .get(target.entity())
                    .is_ok_and(|current| current.revision == revision.0)
        }) {
            continue;
        }
        if let Some(checkout) = checkout {
            cancels.write(CancelCheckout {
                operation: checkout.0,
            });
        }
        commands
            .entity(operation)
            .insert(ResolutionProgress(ResolvePhase::CancelDrain));
    }
}

fn canonical_project(
    operations: Query<(Entity, &Cwd, Option<&ResolutionWork>)>,
    completed: Query<
        BlockingResultData<CanonicalizeOutcome>,
        BlockingResultFilter<CanonicalizeOutcome>,
    >,
    mut effects: ResolutionEffects,
) {
    for (operation, cwd, job) in &operations {
        if !effects.is_phase(operation, ResolvePhase::CanonicalProject) {
            continue;
        }
        let Some(job) = job else {
            let task = effects.request_io(operation, Canonicalize(cwd.0.clone()));
            effects
                .commands
                .entity(operation)
                .insert(ResolutionWork(task));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(CanonicalizeOutcome(Ok(path))), _) => {
                effects.commands.entity(operation).insert(Cwd(path.clone()));
                effects.finish(operation, job.0, ResolvePhase::ValidateProject);
            }
            (Some(CanonicalizeOutcome(Err(error))), _) => {
                effects.fail(operation, Some(job.0), error.clone())
            }
            (None, Some(failed)) => effects.fail(operation, Some(job.0), failed.error.to_string()),
            (None, None) => {}
        }
    }
}

fn validate_project(
    operations: Query<(Entity, &Cwd, &ResolutionProgress, Option<&ResolutionWork>)>,
    completed: Query<BlockingResultData<InspectOutcome>, BlockingResultFilter<InspectOutcome>>,
    mut effects: ResolutionEffects,
) {
    for (operation, cwd, progress, job) in &operations {
        if progress.0 != ResolvePhase::ValidateProject {
            continue;
        }
        let Some(job) = job else {
            let task = effects.request_io(operation, Inspect(cwd.0.clone()));
            effects
                .commands
                .entity(operation)
                .insert(ResolutionWork(task));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(InspectOutcome(Ok(Some(metadata)))), _) if metadata.is_dir() => {
                effects.finish(operation, job.0, ResolvePhase::ChooseCheckout)
            }
            (Some(InspectOutcome(Ok(_))), _) => effects.fail(
                operation,
                Some(job.0),
                "project path is not a directory".into(),
            ),
            (Some(InspectOutcome(Err(error))), _) => {
                effects.fail(operation, Some(job.0), error.clone())
            }
            (None, Some(failed)) => effects.fail(operation, Some(job.0), failed.error.to_string()),
            (None, None) => {}
        }
    }
}

fn choose_checkout(
    operations: Query<(
        Entity,
        &ProjectActivation,
        &Cwd,
        &OperationTarget,
        &OperationTargetRevision,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<BlockingResultData<InspectOutcome>, BlockingResultFilter<InspectOutcome>>,
    root: Res<ManagedWorktreeRoot>,
    mut requests: MessageWriter<SelectBranchCheckout>,
    mut effects: ResolutionEffects,
) {
    for (operation, request, project, target, revision, progress, job) in &operations {
        if progress.0 != ResolvePhase::ChooseCheckout {
            continue;
        }
        if !request.checkout.is_empty() {
            let Some(job) = job else {
                let task = effects.request_io(operation, Inspect(PathBuf::from(&request.checkout)));
                effects
                    .commands
                    .entity(operation)
                    .insert(ResolutionWork(task));
                continue;
            };
            let Ok((outcome, _failed)) = completed.get(job.0) else {
                continue;
            };
            if let Some(InspectOutcome(Ok(Some(metadata)))) = outcome
                && (metadata.is_dir() || metadata.is_symlink())
            {
                effects
                    .commands
                    .entity(operation)
                    .insert(TargetDirectory(request.checkout.clone().into()));
                effects.finish(operation, job.0, ResolvePhase::CanonicalCheckout);
                continue;
            }
            effects.commands.entity(job.0).try_despawn();
            effects
                .commands
                .entity(operation)
                .remove::<ResolutionWork>();
        }
        if request.branch.is_empty() {
            effects.commands.entity(operation).insert((
                TargetDirectory(project.0.clone()),
                ResolutionProgress(ResolvePhase::CanonicalCheckout),
            ));
            continue;
        }
        let checkout = effects
            .commands
            .spawn((
                Name::new("Project branch acquisition"),
                OperationBundle::try_new("project.checkout").expect("fixed project checkout kind"),
                OperationTarget::new(target.entity()),
                OperationTargetRevision(revision.0),
            ))
            .id();
        requests.write(SelectBranchCheckout {
            operation: checkout,
            directory: project.0.clone(),
            managed_root: root.0.clone(),
            branch: request.branch.clone(),
        });
        effects.commands.entity(operation).insert((
            CheckoutWork(checkout),
            ResolutionProgress(ResolvePhase::AwaitCheckout),
        ));
    }
}

fn canonical_checkout(
    operations: Query<(
        Entity,
        &TargetDirectory,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<
        BlockingResultData<CanonicalizeOutcome>,
        BlockingResultFilter<CanonicalizeOutcome>,
    >,
    mut effects: ResolutionEffects,
) {
    for (operation, directory, progress, job) in &operations {
        if progress.0 != ResolvePhase::CanonicalCheckout {
            continue;
        }
        let Some(job) = job else {
            let task = effects.request_io(operation, Canonicalize(directory.0.clone()));
            effects
                .commands
                .entity(operation)
                .insert(ResolutionWork(task));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(CanonicalizeOutcome(Ok(path))), _) => {
                effects
                    .commands
                    .entity(operation)
                    .insert(TargetDirectory(path.clone()));
                effects.finish(operation, job.0, ResolvePhase::CheckoutInfo);
            }
            (Some(CanonicalizeOutcome(Err(error))), _) => {
                effects.fail(operation, Some(job.0), error.clone())
            }
            (None, Some(failed)) => effects.fail(operation, Some(job.0), failed.error.to_string()),
            (None, None) => {}
        }
    }
}

fn checkout_info(
    operations: Query<(
        Entity,
        &TargetDirectory,
        &ProjectActivation,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<BlockingResultData<IdentifyOutcome>, BlockingResultFilter<IdentifyOutcome>>,
    mut effects: ResolutionEffects,
) {
    for (operation, directory, request, progress, job) in &operations {
        if progress.0 != ResolvePhase::CheckoutInfo {
            continue;
        }
        let Some(job) = job else {
            let task = effects.request_io(operation, Identify(directory.0.clone()));
            effects
                .commands
                .entity(operation)
                .insert(ResolutionWork(task));
            continue;
        };
        let Ok((outcome, failed)) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(IdentifyOutcome(Ok(checkout))), _) => {
                effects
                    .commands
                    .entity(operation)
                    .insert(TargetCheckout(checkout.clone()));
                effects.finish(operation, job.0, ResolvePhase::SourceInfo);
            }
            _ if request.branch.is_empty() => {
                effects
                    .commands
                    .entity(operation)
                    .insert(ResolvedWorkspace {
                        startup_dir: directory.0.to_string_lossy().into_owned(),
                        project_dir: directory.0.to_string_lossy().into_owned(),
                        branch: String::new(),
                        worktree: None,
                    });
                effects.finish(operation, job.0, ResolvePhase::Ready);
            }
            _ => effects.fail(
                operation,
                Some(job.0),
                "branch checkout is no longer available".into(),
            ),
        }
    }
}
