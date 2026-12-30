use std::path::PathBuf;

use bevy_ecs::prelude::*;
use vmux_ecs::OperationBundle;
use vmux_git::worktree::CheckoutInfo;

use crate::tab::TabWorktree;
use crate::worktree::TabWorktreeReady;

#[derive(Component, Clone)]
pub(super) struct ResolvedWorkspace {
    pub(super) startup_dir: String,
    pub(super) project_dir: String,
    pub(super) branch: String,
    pub(super) worktree: Option<(TabWorktree, TabWorktreeReady)>,
}

#[derive(Component)]
pub(super) struct ProjectActivation {
    pub(super) webview: Entity,
    pub(super) branch: String,
    pub(super) checkout: String,
}

#[derive(Component)]
pub(super) struct ResolutionWork(pub(super) Entity);

#[derive(Component)]
pub(super) struct CheckoutWork(pub(super) Entity);

#[derive(Component)]
pub(super) struct TargetDirectory(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct TargetCheckout(pub(super) CheckoutInfo);

#[derive(Component)]
pub(super) struct RelativeProject(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct MainProject(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct RepositoryRoot(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct GitDirectory(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct ObservedBranch(pub(super) String);

#[derive(Component)]
pub(super) struct DefaultBase(pub(super) String);

#[derive(Component)]
pub(super) struct ConfiguredBase(pub(super) String);

#[derive(Component)]
pub(super) struct BaseAttempt(pub(super) usize);

#[derive(Component)]
pub(super) struct ResolvedBase(pub(super) String);

impl From<&str> for ResolvedBase {
    fn from(reference: &str) -> Self {
        let reference = reference
            .strip_prefix("refs/remotes/origin/")
            .or_else(|| reference.strip_prefix("refs/heads/"))
            .unwrap_or(reference);
        Self(reference.into())
    }
}

#[derive(Component)]
pub(super) struct ExecutionDirectory(pub(super) PathBuf);

#[derive(Component)]
pub(super) struct ResolutionError(pub(super) String);

#[derive(Component)]
pub(super) struct ErrorObserved;

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) struct ResolutionProgress(pub(super) ResolvePhase);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ResolvePhase {
    CanonicalProject,
    ValidateProject,
    ChooseCheckout,
    CanonicalCheckout,
    CheckoutInfo,
    SourceInfo,
    Head,
    GitDirectory,
    ProjectRoot,
    ConfiguredProjectRoot,
    CanonicalProjectRoot,
    ExecutionDirectory,
    DefaultBase,
    BaseCandidate,
    BaseConfiguration,
    BaseVerify,
    Ready,
    AwaitCheckout,
    Applied,
    Committing,
    Failed,
    CancelDrain,
}

pub(super) struct SpawnResolutionIo<C> {
    pub(super) operation: Entity,
    pub(super) request: C,
}

impl<C: Component> Command for SpawnResolutionIo<C> {
    type Out = ();

    fn apply(self, world: &mut World) {
        if world.get_entity(self.operation).is_err() {
            return;
        }
        let task = world
            .spawn((
                Name::new("Workspace resolution IO"),
                OperationBundle::named("workspace.resolve.io"),
                self.request,
                ChildOf(self.operation),
            ))
            .id();
        world
            .entity_mut(self.operation)
            .insert(ResolutionWork(task));
    }
}

pub(super) struct FinishResolutionStep {
    pub(super) operation: Entity,
    pub(super) job: Entity,
    pub(super) next: ResolvePhase,
}

impl Command for FinishResolutionStep {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Ok(job) = world.get_entity_mut(self.job) {
            job.despawn();
        }
        if let Ok(mut operation) = world.get_entity_mut(self.operation) {
            operation
                .remove::<ResolutionWork>()
                .insert(ResolutionProgress(self.next));
        }
    }
}

pub(super) struct FailResolution {
    pub(super) operation: Entity,
    pub(super) job: Option<Entity>,
    pub(super) error: String,
}

impl Command for FailResolution {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Some(job) = self.job
            && let Ok(job) = world.get_entity_mut(job)
        {
            job.despawn();
        }
        if let Ok(mut operation) = world.get_entity_mut(self.operation) {
            operation.remove::<ResolutionWork>().insert((
                ResolutionError(self.error),
                ResolutionProgress(ResolvePhase::Failed),
            ));
        }
    }
}

#[derive(Component, Default)]
pub(super) struct ProjectActivations {
    pub(super) next_revision: u64,
}

#[derive(serde::Serialize, serde::Deserialize)]
pub(super) struct ProjectActivationOutcome {
    pub(super) path: String,
    pub(super) branch: String,
    pub(super) error: String,
}

impl From<(String, Result<(String, String), String>)> for ProjectActivationOutcome {
    fn from((branch, result): (String, Result<(String, String), String>)) -> Self {
        match result {
            Ok((path, branch)) => Self {
                path,
                branch,
                error: String::new(),
            },
            Err(error) => Self {
                path: String::new(),
                branch,
                error,
            },
        }
    }
}
