use std::collections::HashSet;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
pub use vmux_contract::layout::{PresentationTransition as Transition, TimeoutDisposition};
pub use vmux_ecs::layout::tab::{Layer, LayerOps, Retiring};

use crate::page_context::PendingWorkspaceSelection;
use crate::tab::{Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable};
use crate::worktree::TabWorktreeReady;

#[cfg(test)]
pub(crate) fn with_reset_tab(mut transition: Transition, tab: Entity) -> Transition {
    transition.reset_tab = Some(tab);
    transition
}

#[derive(SystemParam)]
pub(super) struct TransitionCommit<'w, 's> {
    tabs: Query<'w, 's, &'static Tab>,
    retiring: Query<'w, 's, (), With<Retiring>>,
    transitions: Query<'w, 's, &'static Transition>,
    pub(super) commands: Commands<'w, 's>,
}

impl TransitionCommit<'_, '_> {
    pub(super) fn apply(&mut self, transition: &Transition, retired: &mut HashSet<Entity>) {
        let mut pending = vec![transition.clone()];
        while let Some(transition) = pending.pop() {
            if let Some(tab) = transition.reset_tab
                && let Ok(tab_state) = self.tabs.get(tab)
            {
                self.commands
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
            if self.retiring.contains(transition.outgoing)
                && !obligations.contains(&transition.outgoing)
            {
                obligations.push(transition.outgoing);
            }
            for entity in obligations {
                if !retired.insert(entity) {
                    continue;
                }
                if let Ok(nested) = self.transitions.get(entity) {
                    pending.push(nested.clone());
                }
            }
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
