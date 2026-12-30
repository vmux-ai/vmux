use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::event::space::ProjectActivateRequest;
pub use vmux_contract::layout::tab::{Context, PendingWorkspaceSelection, ProjectDirPath};
use vmux_ecs::{
    Cwd, OperationBundle, OperationState, OperationTarget, OperationTargetRevision, UiEvent,
    UiIpcEventPlugin, UiStateWrite,
};
use vmux_git::state::{RepositoryUiState, WorkspaceChanged};

use crate::pane::Pane;
use crate::presentation::Retiring;
use crate::stack::ComputeFocusSet;
use crate::tab::Tab;
use crate::window::WindowScope;
use crate::worktree::{CancelCheckout, CheckoutTargetRevision, ManagedWorktreeRoot};

use activation::ActivationPlugin;
use base::BasePlugin;
use discover::DiscoverPlugin;
use git_page::GitPagePlugin;
use repository::RepositoryPlugin;
use state::{
    CheckoutWork, ProjectActivation, ProjectActivationOutcome, ProjectActivations,
    ResolutionProgress, ResolutionWork, ResolvePhase,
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
        app.add_plugins((
            UiIpcEventPlugin::<(ProjectActivateRequest,)>::default(),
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
        let world = app.world_mut();
        if world
            .query_filtered::<Entity, With<ManagedWorktreeRoot>>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Managed worktree root"),
                ManagedWorktreeRoot::default(),
            ));
        }
        if world
            .query::<&ProjectActivations>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Project activations"),
                ProjectActivations::default(),
            ));
        }
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum ActivationStep {
    Discover,
    Repository,
    Base,
    Finish,
}

fn project_activate(
    trigger: On<UiEvent<ProjectActivateRequest>>,
    pane_entities: Query<Entity, With<Pane>>,
    scope: WindowScope,
    mut activations: Query<&mut ProjectActivations>,
    nodes: Query<(
        Option<&ChildOf>,
        Has<Tab>,
        Has<Retiring>,
        Option<&CheckoutTargetRevision>,
    )>,
    mut commands: Commands,
) {
    let webview = trigger.event().page;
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
                let outcome = ProjectActivationOutcome::from((
                    branch.clone(),
                    Err("target pane is unavailable".to_string()),
                ));
                commands.trigger(UiStateWrite::<RepositoryUiState>::from_event(
                    webview,
                    &WorkspaceChanged {
                        path: outcome.path,
                        branch: outcome.branch,
                        error: outcome.error,
                    },
                ));
                return;
            };
            pane
        }
        None => webview,
    };
    let tab_entity = loop {
        let Ok((parent, is_tab, retiring, _)) = nodes.get(current) else {
            break None;
        };
        if is_tab && !retiring {
            break Some(current);
        }
        let Some(parent) = parent else {
            break None;
        };
        current = parent.parent();
    };
    let Some(tab_entity) = tab_entity else {
        let outcome = ProjectActivationOutcome::from((
            branch.clone(),
            Err("tab workspace is unavailable".to_string()),
        ));
        commands.trigger(UiStateWrite::<RepositoryUiState>::from_event(
            webview,
            &WorkspaceChanged {
                path: outcome.path,
                branch: outcome.branch,
                error: outcome.error,
            },
        ));
        return;
    };
    let after = nodes
        .get(tab_entity)
        .ok()
        .and_then(|(_, _, _, revision)| revision)
        .map_or(0, |revision| revision.0);
    let Ok(mut activations) = activations.single_mut() else {
        return;
    };
    activations.next_revision = activations.next_revision.max(after).wrapping_add(1).max(1);
    let revision = activations.next_revision;
    commands
        .entity(tab_entity)
        .insert(PendingWorkspaceSelection::from((
            path.trim().to_string(),
            branch.clone(),
            revision,
        )));
    commands
        .entity(tab_entity)
        .insert(CheckoutTargetRevision(revision));
    commands.spawn((
        Name::new("Project workspace activation"),
        OperationBundle::named("project.activate").running(),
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
        if target.entity() != changed.entity || revision.0 == current.revision {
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
