use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{Cwd, OperationBundle, OperationTarget, OperationTargetRevision};

use crate::tab::LiveTab;
use crate::worktree::{CancelCheckout, ManagedWorktreeRoot, SelectBranchCheckout};
use vmux_git::worktree::io::{
    BlockingResultData, BlockingResultDataItem, BlockingResultFilter, Canonicalize,
    CanonicalizeOutcome, Identify, IdentifyOutcome, Inspect, InspectOutcome,
};

use super::state::{
    CheckoutWork, FailResolution, FinishResolutionStep, ProjectActivation, ResolutionProgress,
    ResolutionWork, ResolvePhase, ResolvedWorkspace, SpawnResolutionIo, TargetCheckout,
    TargetDirectory,
};
use super::{ActivationStep, PendingWorkspaceSelection};

pub(super) struct DiscoverPlugin;

impl Plugin for DiscoverPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (ProbePhase::Project, ProbePhase::Checkout)
                .chain()
                .in_set(ActivationStep::Discover),
        )
        .add_systems(
            Update,
            (retire, canonical_project, validate_project)
                .chain()
                .in_set(ProbePhase::Project),
        )
        .add_systems(
            Update,
            (choose_checkout, canonical_checkout, checkout_info)
                .chain()
                .in_set(ProbePhase::Checkout),
        );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum ProbePhase {
    Project,
    Checkout,
}

fn retire(
    pending: Query<&PendingWorkspaceSelection>,
    tabs: Query<(), LiveTab>,
    operations: Populated<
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
    operations: Populated<(Entity, &Cwd, &ResolutionProgress, Option<&ResolutionWork>)>,
    completed: Query<
        BlockingResultData<CanonicalizeOutcome>,
        BlockingResultFilter<CanonicalizeOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, cwd, progress, job) in &operations {
        if progress.0 != ResolvePhase::CanonicalProject {
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: Canonicalize(cwd.0.clone()),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(CanonicalizeOutcome(Ok(path))), _) => {
                commands.entity(operation).insert(Cwd(path.clone()));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::ValidateProject,
                });
            }
            (Some(CanonicalizeOutcome(Err(error))), _) => {
                commands.queue(FailResolution {
                    operation,
                    job: Some(job.0),
                    error: error.clone(),
                });
            }
            (None, Some(failed)) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: failed.error.to_string(),
            }),
            (None, None) => {}
        }
    }
}

fn validate_project(
    operations: Populated<(Entity, &Cwd, &ResolutionProgress, Option<&ResolutionWork>)>,
    completed: Query<BlockingResultData<InspectOutcome>, BlockingResultFilter<InspectOutcome>>,
    mut commands: Commands,
) {
    for (operation, cwd, progress, job) in &operations {
        if progress.0 != ResolvePhase::ValidateProject {
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: Inspect(cwd.0.clone()),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(InspectOutcome(Ok(Some(metadata)))), _) if metadata.is_dir() => {
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::ChooseCheckout,
                });
            }
            (Some(InspectOutcome(Ok(_))), _) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: "project path is not a directory".into(),
            }),
            (Some(InspectOutcome(Err(error))), _) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: error.clone(),
            }),
            (None, Some(failed)) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: failed.error.to_string(),
            }),
            (None, None) => {}
        }
    }
}

fn choose_checkout(
    operations: Populated<(
        Entity,
        &ProjectActivation,
        &Cwd,
        &OperationTarget,
        &OperationTargetRevision,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<BlockingResultData<InspectOutcome>, BlockingResultFilter<InspectOutcome>>,
    root: Single<&ManagedWorktreeRoot>,
    mut requests: MessageWriter<SelectBranchCheckout>,
    mut commands: Commands,
) {
    for (operation, request, project, target, revision, progress, job) in &operations {
        if progress.0 != ResolvePhase::ChooseCheckout {
            continue;
        }
        if !request.checkout.is_empty() {
            let Some(job) = job else {
                commands.queue(SpawnResolutionIo {
                    operation,
                    request: Inspect(PathBuf::from(&request.checkout)),
                });
                continue;
            };
            let Ok(BlockingResultDataItem { outcome, .. }) = completed.get(job.0) else {
                continue;
            };
            if let Some(InspectOutcome(Ok(Some(metadata)))) = outcome
                && (metadata.is_dir() || metadata.is_symlink())
            {
                commands
                    .entity(operation)
                    .insert(TargetDirectory(request.checkout.clone().into()));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::CanonicalCheckout,
                });
                continue;
            }
            commands.entity(job.0).try_despawn();
            commands.entity(operation).remove::<ResolutionWork>();
        }
        if request.branch.is_empty() {
            commands.entity(operation).insert((
                TargetDirectory(project.0.clone()),
                ResolutionProgress(ResolvePhase::CanonicalCheckout),
            ));
            continue;
        }
        let checkout = commands
            .spawn((
                Name::new("Project branch acquisition"),
                OperationBundle::named("project.checkout"),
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
        commands.entity(operation).insert((
            CheckoutWork(checkout),
            ResolutionProgress(ResolvePhase::AwaitCheckout),
        ));
    }
}

fn canonical_checkout(
    operations: Populated<(
        Entity,
        &TargetDirectory,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<
        BlockingResultData<CanonicalizeOutcome>,
        BlockingResultFilter<CanonicalizeOutcome>,
    >,
    mut commands: Commands,
) {
    for (operation, directory, progress, job) in &operations {
        if progress.0 != ResolvePhase::CanonicalCheckout {
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: Canonicalize(directory.0.clone()),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(CanonicalizeOutcome(Ok(path))), _) => {
                commands
                    .entity(operation)
                    .insert(TargetDirectory(path.clone()));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::CheckoutInfo,
                });
            }
            (Some(CanonicalizeOutcome(Err(error))), _) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: error.clone(),
            }),
            (None, Some(failed)) => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: failed.error.to_string(),
            }),
            (None, None) => {}
        }
    }
}

fn checkout_info(
    operations: Populated<(
        Entity,
        &TargetDirectory,
        &ProjectActivation,
        &ResolutionProgress,
        Option<&ResolutionWork>,
    )>,
    completed: Query<BlockingResultData<IdentifyOutcome>, BlockingResultFilter<IdentifyOutcome>>,
    mut commands: Commands,
) {
    for (operation, directory, request, progress, job) in &operations {
        if progress.0 != ResolvePhase::CheckoutInfo {
            continue;
        }
        let Some(job) = job else {
            commands.queue(SpawnResolutionIo {
                operation,
                request: Identify(directory.0.clone()),
            });
            continue;
        };
        let Ok(BlockingResultDataItem { outcome, failed }) = completed.get(job.0) else {
            continue;
        };
        match (outcome, failed) {
            (Some(IdentifyOutcome(Ok(checkout))), _) => {
                commands
                    .entity(operation)
                    .insert(TargetCheckout(checkout.clone()));
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::SourceInfo,
                });
            }
            _ if request.branch.is_empty() => {
                commands.entity(operation).insert(ResolvedWorkspace {
                    startup_dir: directory.0.to_string_lossy().into_owned(),
                    project_dir: directory.0.to_string_lossy().into_owned(),
                    branch: String::new(),
                    worktree: None,
                });
                commands.queue(FinishResolutionStep {
                    operation,
                    job: job.0,
                    next: ResolvePhase::Ready,
                });
            }
            _ => commands.queue(FailResolution {
                operation,
                job: Some(job.0),
                error: "branch checkout is no longer available".into(),
            }),
        }
    }
}
