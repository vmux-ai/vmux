use std::collections::HashSet;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
pub use vmux_contract::layout::tab::{Layer, Retiring};
pub use vmux_contract::layout::{PresentationTransition as Transition, TimeoutDisposition};

use crate::page_context::PendingWorkspaceSelection;
use crate::tab::{Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable};
use crate::worktree::TabWorktreeReady;

use super::commit::{ExpireSet, PresentationDirty, PresentationSettlePhase};

pub(super) struct TransitionPlugin;

impl Plugin for TransitionPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<CommitTransitionBatch>()
            .add_systems(
                First,
                (commit, ApplyDeferred, retire).chain().after(ExpireSet),
            )
            .add_systems(
                PostUpdate,
                commit
                    .in_set(PresentationSettlePhase::Commit)
                    .run_if(on_message::<PresentationDirty>),
            );
    }
}

#[cfg(test)]
pub(crate) fn with_reset_tab(mut transition: Transition, tab: Entity) -> Transition {
    transition.reset_tab = Some(tab);
    transition
}

#[derive(Message)]
pub(super) struct CommitTransitionBatch {
    pub(super) transitions: Vec<Transition>,
    pub(super) retained: Vec<(Entity, Entity)>,
}

fn commit(
    mut batches: PopulatedMessageReader<CommitTransitionBatch>,
    tabs: Query<&Tab>,
    retiring: Query<(), With<Retiring>>,
    transitions: Query<&Transition>,
    mut commands: Commands,
) {
    for batch in batches.read() {
        let mut retired = HashSet::new();
        let mut pending: Vec<Transition> = batch.transitions.iter().rev().cloned().collect();
        while let Some(transition) = pending.pop() {
            if let Some(tab) = transition.reset_tab
                && let Ok(tab_state) = tabs.get(tab)
            {
                commands
                    .entity(tab)
                    .insert(Tab {
                        name: tab_state.name.clone(),
                        startup_dir: None,
                    })
                    .remove::<(
                        TabWorkspace,
                        TabWorktree,
                        TabDirDecided,
                        TabWorktreeUnavailable,
                        TabWorktreeReady,
                        PendingWorkspaceSelection,
                    )>();
            }
            let mut obligations = transition.retire;
            if retiring.contains(transition.outgoing) && !obligations.contains(&transition.outgoing)
            {
                obligations.push(transition.outgoing);
            }
            for entity in obligations {
                if !retired.insert(entity) {
                    continue;
                }
                if let Ok(nested) = transitions.get(entity) {
                    pending.push(nested.clone());
                }
            }
        }
        let retained_outgoing: HashSet<Entity> = batch
            .retained
            .iter()
            .filter_map(|(owner, outgoing)| (!retired.contains(owner)).then_some(*outgoing))
            .collect();
        for entity in retired {
            if !retained_outgoing.contains(&entity)
                && let Ok(mut entity) = commands.get_entity(entity)
            {
                entity.try_insert(Retired);
            }
        }
    }
}

fn retire(retired: Populated<Entity, With<Retired>>, mut commands: Commands) {
    for entity in &retired {
        if let Ok(mut entity) = commands.get_entity(entity) {
            entity.try_despawn();
        }
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct Retired;

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(crate) struct TransitionRollback;

#[cfg(test)]
mod tests {
    use super::*;
    use bevy_ecs::component::StorageType;

    #[test]
    fn transition_markers_use_sparse_set_storage() {
        let mut world = World::new();
        for id in [
            world.register_component::<Retiring>(),
            world.register_component::<Retired>(),
            world.register_component::<TransitionRollback>(),
        ] {
            assert_eq!(
                world.components().get_info(id).unwrap().storage_type(),
                StorageType::SparseSet
            );
        }
    }
}
