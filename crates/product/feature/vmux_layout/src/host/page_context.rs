use std::env;
use std::path::PathBuf;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use bevy_cef::prelude::{UiEventPlugin, UiInput};
use vmux_ecs::event::space::ProjectActivateRequest;
use vmux_ecs::{
    Cwd, Operation, OperationPlugin, OperationState, OperationTarget, OperationTargetRevision,
};
use vmux_path::PathIdentity;

use crate::pane::Pane;
use crate::space::{EffectiveStartupDir, SpaceHierarchy};
use crate::stack::ComputeFocusSet;
use crate::tab::{TabHierarchy, TabWorkspace, TabWorktree};
use crate::window::WindowScope;
use crate::worktree::{
    CancelCheckout, CheckoutPlugin, CheckoutTargetRevision, ManagedWorktreeRoot,
};

use activation::ActivationPlugin;
use base::BasePlugin;
use discover::DiscoverPlugin;
use git_page::GitPagePlugin;
use repository::RepositoryPlugin;
use state::{
    CheckoutWork, ProjectActivation, ProjectActivationContext, ProjectActivationOutcome,
    ProjectActivations, ResolutionProgress, ResolutionWork, ResolvePhase,
};

mod activation;
mod base;
mod discover;
mod git_page;
mod repository;
mod state;
#[cfg(test)]
mod tests;

pub struct PageContextPlugin;

impl Plugin for PageContextPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<OperationPlugin>() {
            app.add_plugins(OperationPlugin);
        }
        if !app.is_plugin_added::<CheckoutPlugin>() {
            app.add_plugins(CheckoutPlugin);
        }
        app.init_resource::<ProjectActivations>()
            .init_resource::<ManagedWorktreeRoot>()
            .add_plugins((
                UiEventPlugin::<(ProjectActivateRequest,)>::default(),
                GitPagePlugin,
                DiscoverPlugin,
                RepositoryPlugin,
                BasePlugin,
                ActivationPlugin,
            ))
            .add_observer(project_activate)
            .add_observer(selection_changed)
            .configure_sets(
                Update,
                (
                    ActivationStep::Discover,
                    ActivationStep::Repository,
                    ActivationStep::Base,
                    ActivationStep::Finish,
                )
                    .chain()
                    .after(ComputeFocusSet),
            );
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ActivationStep {
    Discover,
    Repository,
    Base,
    Finish,
}

#[derive(SystemParam)]
pub struct Context<'w, 's> {
    tabs: TabHierarchy<'w, 's>,
    hierarchy: SpaceHierarchy<'w, 's>,
    spaces: Query<'w, 's, &'static EffectiveStartupDir>,
    workspaces: Query<'w, 's, (Option<&'static TabWorkspace>, Option<&'static TabWorktree>)>,
}

impl Context<'_, '_> {
    pub fn tab(&self, entity: Entity) -> Option<Entity> {
        self.tabs.entity(entity)
    }

    pub fn directory(&self, entity: Entity) -> Option<PathBuf> {
        let startup = self
            .tabs
            .startup_dir(entity)
            .filter(|directory| !directory.is_empty());
        if let Some(directory) = startup.as_ref()
            && directory != "/"
        {
            return Some(PathBuf::from(directory));
        }
        if let Some(tab) = self.tabs.entity(entity)
            && let Ok((workspace, worktree)) = self.workspaces.get(tab)
        {
            if let Some(worktree) = worktree
                && !worktree.checkout_dir.is_empty()
            {
                return Some(PathBuf::from(&worktree.checkout_dir));
            }
            if let Some(workspace) = workspace
                && !workspace.project_dir.is_empty()
            {
                return Some(PathBuf::from(&workspace.project_dir));
            }
        }
        self.hierarchy
            .get(entity)
            .and_then(|space| self.spaces.get(space).ok())
            .and_then(|directory| directory.0.clone())
            .or_else(|| startup.map(PathBuf::from))
            .or_else(|| env::current_dir().ok())
    }

    pub fn project_directory(&self, entity: Entity) -> Option<PathBuf> {
        if let Some(tab) = self.tabs.entity(entity)
            && let Ok((workspace, worktree)) = self.workspaces.get(tab)
        {
            if let Some(workspace) = workspace
                && !workspace.project_dir.is_empty()
            {
                return Some(PathBuf::from(&workspace.project_dir));
            }
            if let Some(worktree) = worktree
                && !worktree.repo_root.is_empty()
            {
                return Some(PathBuf::from(&worktree.repo_root));
            }
        }
        None
    }
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct PendingWorkspaceSelection {
    project_dir: String,
    branch: String,
    revision: u64,
}

impl PendingWorkspaceSelection {
    pub fn new(project_dir: String, branch: String, revision: u64) -> Self {
        Self {
            project_dir: ProjectDirPath(&project_dir).normalize(),
            branch: branch.trim().to_string(),
            revision,
        }
    }
}

pub struct PendingWorkspaceSelectionOps<'a>(pub &'a PendingWorkspaceSelection);

impl<'a> PendingWorkspaceSelectionOps<'a> {
    pub fn branch(&self) -> &'a str {
        &self.0.branch
    }

    pub fn project_dir(&self) -> &'a str {
        &self.0.project_dir
    }

    pub fn matches_project_dir(&self, project_dir: &str) -> bool {
        self.0.project_dir == ProjectDirPath(project_dir).normalize()
    }

    pub fn revision(&self) -> u64 {
        self.0.revision
    }
}

#[derive(Clone, Copy)]
struct ProjectDirPath<'a>(&'a str);

impl ProjectDirPath<'_> {
    fn normalize(self) -> String {
        let project_dir = self.0.trim();
        if project_dir.is_empty() {
            return String::new();
        }
        PathIdentity::lexical(project_dir)
            .into_path_buf()
            .to_string_lossy()
            .into_owned()
    }
}

fn project_activate(
    trigger: On<UiInput<ProjectActivateRequest>>,
    pane_entities: Query<Entity, With<Pane>>,
    scope: WindowScope,
    mut activations: ResMut<ProjectActivations>,
    target_revisions: Query<&CheckoutTargetRevision>,
    mut context: ProjectActivationContext,
) {
    let webview = trigger.event().webview;
    let ProjectActivateRequest {
        path,
        branch,
        checkout,
        pane_id,
    } = &trigger.event().payload;
    let mut current = match pane_id {
        Some(pane_id) => {
            let Some(pane) = pane_entities.iter().find(|entity| {
                entity.to_bits() == *pane_id && scope.contains_current_space(webview, *entity)
            }) else {
                context.publish(
                    ProjectActivationOutcome::from_result(
                        branch.clone(),
                        Err("target pane is unavailable".to_string()),
                    ),
                    webview,
                    None,
                );
                return;
            };
            pane
        }
        None => webview,
    };
    let tab_entity = loop {
        if context.tabs.contains(current) {
            break Some(current);
        }
        let Ok(parent) = context.child_of.get(current) else {
            break None;
        };
        current = parent.parent();
    };
    let Some(tab_entity) = tab_entity else {
        context.publish(
            ProjectActivationOutcome::from_result(
                branch.clone(),
                Err("tab workspace is unavailable".to_string()),
            ),
            webview,
            None,
        );
        return;
    };
    let revision = state::ProjectActivationsMut(&mut activations).next_revision(
        target_revisions
            .get(tab_entity)
            .map_or(0, |revision| revision.0),
    );
    context
        .commands
        .entity(tab_entity)
        .insert(PendingWorkspaceSelection::new(
            path.trim().to_string(),
            branch.clone(),
            revision,
        ));
    context
        .commands
        .entity(tab_entity)
        .insert(CheckoutTargetRevision(revision));
    context.commands.spawn((
        Name::new("Project workspace activation"),
        Operation::bundle("project.activate")
            .expect("fixed project activation kind")
            .running(),
        OperationTarget::new(tab_entity),
        OperationTargetRevision(revision),
        Cwd(PathBuf::from(path.trim())),
        ProjectActivation {
            webview,
            branch: branch.trim().to_string(),
            checkout: checkout.trim().to_string(),
        },
        ResolutionProgress(ResolvePhase::CanonicalProject),
    ));
}

fn selection_changed(
    changed: On<Insert<PendingWorkspaceSelection>>,
    pending: Query<&PendingWorkspaceSelection>,
    operations: Query<
        (
            Entity,
            &OperationTarget,
            &OperationTargetRevision,
            Option<&ResolutionWork>,
            Option<&CheckoutWork>,
        ),
        With<ProjectActivation>,
    >,
    mut cancels: MessageWriter<CancelCheckout>,
    mut commands: Commands,
) {
    let Ok(current) = pending.get(changed.entity) else {
        return;
    };
    for (operation, target, revision, io, checkout) in &operations {
        if target.entity() != changed.entity
            || revision.0 == PendingWorkspaceSelectionOps(current).revision()
        {
            continue;
        }
        if let Some(checkout) = checkout {
            cancels.write(CancelCheckout {
                operation: checkout.0,
            });
        }
        if io.is_none() && checkout.is_none() {
            commands
                .entity(operation)
                .remove::<(ProjectActivation, ResolutionProgress)>()
                .insert(OperationState::Canceled);
        } else {
            commands
                .entity(operation)
                .insert(ResolutionProgress(ResolvePhase::CancelDrain));
        }
    }
}
