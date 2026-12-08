use std::collections::HashSet;
use std::time::{Duration, Instant};

use bevy::ecs::entity::EntityHashSet;
use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::Active;

use crate::page_context::PendingWorkspaceSelection;
use crate::tab::{Tab, TabDirDecided, TabWorkspace, TabWorktree, TabWorktreeUnavailable};
use crate::worktree::TabWorktreeReady;

#[derive(Component, Clone, Debug)]
pub struct Transition {
    outgoing: Entity,
    retire: Vec<Entity>,
    pub(super) reset_tab: Option<Entity>,
    pub(super) timeout: TimeoutDisposition,
    pub(super) deadline: Instant,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TimeoutDisposition {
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
        let mut transition = Self {
            outgoing,
            retire: vec![retire],
            reset_tab: None,
            timeout: TimeoutDisposition::Commit,
            deadline: Instant::now() + Duration::from_secs(10),
        };
        if let Some(pending) = pending {
            TransitionMut(&mut transition).absorb(pending);
        }
        transition
    }

    pub fn reset_tab(mut self, tab: Entity) -> Self {
        self.reset_tab = Some(tab);
        self
    }
}

#[derive(Clone, Copy)]
pub struct TransitionOps<'a>(pub &'a Transition);

impl<'a> TransitionOps<'a> {
    pub fn outgoing(self) -> Entity {
        self.0.outgoing
    }

    pub fn retired(self) -> &'a [Entity] {
        &self.0.retire
    }

    pub(crate) fn cancelable(self) -> bool {
        self.0.retire.is_empty()
            && self.0.reset_tab.is_none()
            && self.0.timeout == TimeoutDisposition::Rollback
    }

    pub(super) fn timed_out(self) -> bool {
        self.timed_out_at(Instant::now())
    }

    pub(super) fn timed_out_at(self, now: Instant) -> bool {
        now >= self.0.deadline
    }
}

pub struct TransitionMut<'a>(pub &'a mut Transition);

impl TransitionMut<'_> {
    pub(super) fn absorb(&mut self, superseded: &Transition) {
        let mut retained = self.0.retire.iter().copied().collect::<EntityHashSet>();
        for entity in &superseded.retire {
            if retained.insert(*entity) {
                self.0.retire.push(*entity);
            }
        }
        if self.0.reset_tab.is_none() {
            self.0.reset_tab = superseded.reset_tab;
        }
        if superseded.timeout == TimeoutDisposition::Commit {
            self.0.timeout = TimeoutDisposition::Commit;
        }
    }

    pub(crate) fn retire(&mut self, entity: Entity) {
        if !self.0.retire.contains(&entity) {
            self.0.retire.push(entity);
        }
        self.0.timeout = TimeoutDisposition::Commit;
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

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layer {
    Current,
    Incoming,
    Retained,
    #[default]
    Hidden,
}

#[derive(Clone, Copy)]
pub struct LayerOps(pub Layer);

impl LayerOps {
    pub fn visible(self) -> bool {
        self.0 != Layer::Hidden
    }

    pub fn interactive(self) -> bool {
        self.0 == Layer::Current
    }
}

#[derive(Component)]
pub struct Retiring;

#[derive(Component)]
pub(super) struct Retired;

#[derive(Component)]
pub(crate) struct TransitionRollback;

#[derive(SystemParam)]
pub struct Projection<'w, 's> {
    transitions: Query<'w, 's, (Entity, &'static Transition, Has<Active>)>,
}

impl Projection<'_, '_> {
    pub fn outgoing(&self, incoming: Entity) -> Option<Entity> {
        self.transitions
            .get(incoming)
            .ok()
            .map(|(_, transition, _)| TransitionOps(transition).outgoing())
    }

    pub fn visible(&self, selected: Entity, candidate: Entity) -> bool {
        if selected == candidate {
            return true;
        }
        let mut current = selected;
        let mut visited = Vec::new();
        for _ in 0..32 {
            if visited.contains(&current) {
                return false;
            }
            visited.push(current);
            let Some(outgoing) = self.outgoing(current) else {
                return false;
            };
            if outgoing == candidate {
                return true;
            }
            current = outgoing;
        }
        false
    }

    pub fn retained(&self, selected: Entity) -> Option<Entity> {
        let mut current = selected;
        let mut retained = None;
        let mut visited = Vec::new();
        for _ in 0..32 {
            if visited.contains(&current) {
                break;
            }
            visited.push(current);
            let Some(outgoing) = self.outgoing(current) else {
                break;
            };
            retained = Some(outgoing);
            current = outgoing;
        }
        retained
    }

    pub fn retaining(&self, candidate: Entity) -> Option<(Entity, Transition)> {
        for (incoming, transition, active) in &self.transitions {
            if !active || incoming == candidate || !self.visible(incoming, candidate) {
                continue;
            }
            return Some((incoming, transition.clone()));
        }
        None
    }

    pub(super) fn cancelable_path(
        &self,
        selected: Entity,
        retained: Entity,
    ) -> Option<Vec<Entity>> {
        let mut current = selected;
        let mut owners = Vec::new();
        for _ in 0..32 {
            if current == retained {
                return Some(owners);
            }
            let (_, transition, _) = self.transitions.get(current).ok()?;
            if !TransitionOps(transition).cancelable() || owners.contains(&current) {
                return None;
            }
            owners.push(current);
            current = TransitionOps(transition).outgoing();
        }
        None
    }
}
