use std::collections::HashSet;
use std::time::{Duration, Instant};

use bevy::ecs::entity::EntityHashSet;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
pub use vmux_ecs::layout::tab::{Layer, LayerOps, Retiring};

use crate::page_context::PendingWorkspaceSelection;
use crate::tab::{Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable};
use crate::worktree::TabWorktreeReady;

#[derive(Component, Clone, Debug)]
pub struct Transition {
    pub outgoing: Entity,
    pub retire: Vec<Entity>,
    pub(crate) reset_tab: Option<Entity>,
    pub(crate) timeout: TimeoutDisposition,
    pub(super) deadline: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TimeoutDisposition {
    Rollback,
    Commit,
}

impl PartialEq for Transition {
    fn eq(&self, other: &Self) -> bool {
        self.outgoing == other.outgoing
            && self.retire == other.retire
            && self.reset_tab == other.reset_tab
            && self.timeout == other.timeout
    }
}

impl Eq for Transition {}

impl Transition {
    pub fn retain(outgoing: Entity) -> Self {
        Self {
            outgoing,
            retire: Vec::new(),
            reset_tab: None,
            timeout: TimeoutDisposition::Rollback,
            deadline: Instant::now() + Duration::from_secs(10),
        }
    }

    pub fn retiring(outgoing: Entity, retire: Entity, pending: Option<&Self>) -> Self {
        let mut transition = Self::retain(outgoing);
        transition.retire = vec![retire];
        transition.timeout = TimeoutDisposition::Commit;
        if let Some(pending) = pending {
            let mut retained = transition.retire.iter().copied().collect::<EntityHashSet>();
            for entity in &pending.retire {
                if retained.insert(*entity) {
                    transition.retire.push(*entity);
                }
            }
            if transition.reset_tab.is_none() {
                transition.reset_tab = pending.reset_tab;
            }
            if pending.timeout == TimeoutDisposition::Commit {
                transition.timeout = TimeoutDisposition::Commit;
            }
        }
        transition
    }

    pub fn reset_tab(mut self, tab: Entity) -> Self {
        self.reset_tab = Some(tab);
        self
    }

    pub fn with_retired(mut self, entity: Entity) -> Self {
        if !self.retire.contains(&entity) {
            self.retire.push(entity);
        }
        self.timeout = TimeoutDisposition::Commit;
        self
    }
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
    use bevy::ecs::component::StorageType;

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
