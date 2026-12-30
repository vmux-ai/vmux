use std::path::{Path, PathBuf};

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_contract::git_url::IsGitPageUrl;
use vmux_ecs::{OperationBundle, PageMetadata, UiStateWrite};
use vmux_git::state::{RepositoryUiState, WorkspaceChanged};
use vmux_git::worktree::CheckoutInfo;

use crate::presentation::Retiring;
use crate::tab::{Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable};
use crate::worktree::{GeneratedTabName, TabWorktreeReady};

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
    path: String,
    branch: String,
    error: String,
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

#[derive(SystemParam)]
pub(super) struct ProjectActivationContext<'w, 's> {
    pub(super) tabs: Query<'w, 's, &'static mut Tab, Without<Retiring>>,
    pub(super) child_of: Query<'w, 's, &'static ChildOf>,
    pages: Query<'w, 's, (Entity, &'static PageMetadata)>,
    pub(super) commands: Commands<'w, 's>,
}

impl ProjectActivationContext<'_, '_> {
    pub(super) fn publish(
        &mut self,
        outcome: ProjectActivationOutcome,
        webview: Entity,
        tab: Option<Entity>,
    ) {
        let event = WorkspaceChanged {
            path: outcome.path,
            branch: outcome.branch,
            error: outcome.error,
        };
        let Some(tab) = tab else {
            self.commands
                .trigger(UiStateWrite::<RepositoryUiState>::from_event(
                    webview, &event,
                ));
            return;
        };
        for (page, metadata) in &self.pages {
            if !IsGitPageUrl::from(metadata.url.as_str()).0 {
                continue;
            }
            let mut current = page;
            loop {
                if current == tab {
                    self.commands
                        .trigger(UiStateWrite::<RepositoryUiState>::from_event(page, &event));
                    break;
                }
                let Ok(parent) = self.child_of.get(current) else {
                    break;
                };
                current = parent.parent();
            }
        }
    }

    pub(super) fn apply(
        &mut self,
        selection: ResolvedWorkspace,
        tab_entity: Entity,
    ) -> Result<(String, String), String> {
        let ResolvedWorkspace {
            startup_dir,
            project_dir,
            branch,
            worktree,
        } = selection;
        let mut tab = self
            .tabs
            .get_mut(tab_entity)
            .map_err(|error| error.to_string())?;
        tab.startup_dir = Some(startup_dir.clone());
        if GeneratedTabName::from(tab.name.as_str()).0
            && let Some(name) = Path::new(&project_dir)
                .file_name()
                .and_then(|name| name.to_str())
            && !name.is_empty()
        {
            tab.name = name.to_string();
        }
        let mut entity = self.commands.entity(tab_entity);
        entity.insert((TabWorkspace { project_dir }, TabDirDecided));
        match worktree {
            Some((metadata, ready)) => {
                entity
                    .insert((metadata, ready))
                    .remove::<TabWorktreeUnavailable>();
            }
            None => {
                entity.remove::<(TabWorktree, TabWorktreeReady, TabWorktreeUnavailable)>();
            }
        }
        Ok((startup_dir, branch))
    }
}
