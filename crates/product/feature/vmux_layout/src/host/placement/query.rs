use std::collections::BTreeSet;

use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use bevy_window::Window;
use vmux_cef::prelude::HostWindow;
use vmux_ecs::page::{PageManifest, PagePlacement, PageSplitAxis};
use vmux_ecs::{EntityTarget, PageMetadata, PageOpenTask};

use crate::pane::{Pane, PaneSplit, PaneSplitDirection, SpawnSeq};
use crate::space::Space;
use crate::stack::Stack;
use crate::tab::Tab;

use super::fit::SplitFit;
use super::{CreatedStack, OpenIntent, Routed, Unplaced};

#[derive(Component, Clone, Copy, PartialEq, Eq)]
pub(super) struct Scope {
    tab: Option<Entity>,
    space: Option<Entity>,
    window: Option<Entity>,
}

#[derive(SystemParam)]
pub(crate) struct PlacementTopology<'w, 's> {
    panes: Query<'w, 's, (), With<Pane>>,
    splits: Query<'w, 's, &'static PaneSplit>,
    children: Query<'w, 's, &'static Children>,
    parents: Query<'w, 's, &'static ChildOf>,
    tabs: Query<'w, 's, (), With<Tab>>,
    spaces: Query<'w, 's, (), With<Space>>,
    hosts: Query<'w, 's, &'static HostWindow>,
    windows: Query<'w, 's, (), With<Window>>,
}

impl PlacementTopology<'_, '_> {
    pub(super) fn scope(&self, pane: Entity) -> Option<Scope> {
        if !self.panes.contains(pane) {
            return None;
        }
        let mut scope = Scope {
            tab: None,
            space: None,
            window: None,
        };
        let mut current = pane;
        for _ in 0..128 {
            if self.tabs.contains(current) {
                scope.tab = Some(current);
            }
            if self.spaces.contains(current) {
                scope.space = Some(current);
            }
            if let Ok(host) = self.hosts.get(current) {
                scope.window = Some(host.0);
            }
            let Ok(parent) = self.parents.get(current) else {
                return Some(scope);
            };
            current = parent.parent();
        }
        None
    }

    pub(super) fn tab(&self, pane: Entity) -> Option<Entity> {
        self.scope(pane).and_then(|scope| scope.tab)
    }

    pub(super) fn valid(&self, pane: Entity, scope: Scope) -> bool {
        self.scope(pane) == Some(scope)
            && scope
                .window
                .is_none_or(|window| self.windows.contains(window))
    }

    pub(super) fn parent(&self, entity: Entity) -> Option<Entity> {
        self.parents.get(entity).ok().map(ChildOf::parent)
    }

    pub(super) fn is_split(&self, pane: Entity) -> bool {
        self.splits.contains(pane)
    }

    pub(super) fn leaves(&self, anchor: Entity) -> Vec<Entity> {
        let root = self.tab(anchor).unwrap_or(anchor);
        let mut leaves = Vec::new();
        let mut pending = vec![root];
        let mut visited = BTreeSet::new();
        while let Some(entity) = pending.pop() {
            if !visited.insert(entity) {
                continue;
            }
            if self.panes.contains(entity) && !self.splits.contains(entity) {
                leaves.push(entity);
            }
            if let Ok(children) = self.children.get(entity) {
                pending.extend(children.iter().rev());
            }
        }
        leaves
    }

    pub(super) fn sibling(
        &self,
        pane: Entity,
        direction: vmux_api::open_target::PaneDirection,
    ) -> Option<Entity> {
        let parent = self.parent(pane)?;
        let split = self.splits.get(parent).ok()?;
        if split.direction != PaneSplitDirection::from(direction) {
            return None;
        }
        let children = self.children.get(parent).ok()?;
        let index = children.iter().position(|entity| entity == pane)?;
        let next = match direction {
            vmux_api::open_target::PaneDirection::Left
            | vmux_api::open_target::PaneDirection::Top => index.checked_sub(1)?,
            vmux_api::open_target::PaneDirection::Right
            | vmux_api::open_target::PaneDirection::Bottom => index + 1,
        };
        children.get(next).copied()
    }
}

#[derive(SystemParam)]
pub(crate) struct PlacementStacks<'w, 's> {
    stacks: Query<'w, 's, (), With<Stack>>,
    unplaced: Query<'w, 's, (), With<Unplaced>>,
    tasks: Query<'w, 's, &'static PageOpenTask>,
    navigations: Query<'w, 's, &'static vmux_ecs::PageNavigation>,
    routed: Query<
        'w,
        's,
        (
            &'static EntityTarget<Stack>,
            &'static OpenIntent,
            Has<CreatedStack>,
        ),
        With<Routed>,
    >,
}

impl PlacementStacks<'_, '_> {
    pub(super) fn stack_exists(&self, stack: Entity) -> bool {
        self.stacks.contains(stack)
    }

    pub(super) fn unadmitted(&self, stack: Entity, topology: &PlacementTopology) -> bool {
        self.stacks.contains(stack)
            && self.unplaced.contains(stack)
            && topology.parent(stack).is_none()
    }

    pub(super) fn navigation(&self, stack: Entity) -> Option<vmux_ecs::PageOpenId> {
        self.navigations
            .get(stack)
            .ok()
            .map(|nav| vmux_ecs::PageNavigationOps(*nav).id())
    }

    fn pending_url(&self, stack: Entity) -> Option<&str> {
        for (target, intent, _) in &self.routed {
            if vmux_ecs::EntityTargetOps(*target).entity() == stack {
                return Some(&intent.url);
            }
        }
        for task in &self.tasks {
            if task.stack == stack {
                return Some(&task.url);
            }
        }
        None
    }

    pub(super) fn fresh(&self, stack: Entity) -> bool {
        self.routed
            .iter()
            .any(|(t, _, c)| c && vmux_ecs::EntityTargetOps(*t).entity() == stack)
    }

    pub(super) fn stacks(&self, pane: Entity, topology: &PlacementTopology) -> Vec<Entity> {
        topology
            .children
            .get(pane)
            .into_iter()
            .flatten()
            .copied()
            .filter(|c| self.stacks.contains(*c) && !self.unplaced.contains(*c))
            .collect()
    }

    pub(super) fn reuse(
        &self,
        anchor: Entity,
        url: &str,
        include_pending: bool,
        topology: &PlacementTopology,
        policy: &PlacementPolicy,
    ) -> Option<Entity> {
        let scope = topology.scope(anchor)?;
        let root = scope.space.or(scope.tab)?;
        let mut pending = vec![root];
        let mut visited = BTreeSet::new();
        while let Some(entity) = pending.pop() {
            if !visited.insert(entity) {
                continue;
            }
            if self.stacks.contains(entity)
                && !self.unplaced.contains(entity)
                && (include_pending || !self.fresh(entity))
                && policy.stack_url(entity, self).is_some_and(|current| {
                    PagePlacement::reuses_urls(policy.manifests.iter(), url, current)
                })
            {
                return Some(entity);
            }
            if let Ok(children) = topology.children.get(entity) {
                pending.extend(children.iter().rev());
            }
        }
        None
    }
}

#[derive(SystemParam)]
pub(crate) struct PlacementPolicy<'w, 's> {
    metadata: Query<'w, 's, &'static PageMetadata, With<Stack>>,
    sequences: Query<'w, 's, &'static SpawnSeq>,
    manifests: Query<'w, 's, &'static PageManifest>,
}

impl PlacementPolicy<'_, '_> {
    pub(super) fn stack_url<'a>(
        &'a self,
        stack: Entity,
        stacks: &'a PlacementStacks,
    ) -> Option<&'a str> {
        stacks
            .pending_url(stack)
            .or_else(|| self.metadata.get(stack).ok().map(|p| p.url.as_str()))
    }

    pub(super) fn placement(&self, url: &str) -> PagePlacement {
        PagePlacement::from((self.manifests.iter(), url))
    }

    fn pane_info(
        &self,
        pane: Entity,
        topology: &PlacementTopology,
        stacks: &PlacementStacks,
    ) -> (BTreeSet<&'static str>, bool) {
        let (mut groups, mut auxiliary) = (BTreeSet::new(), false);
        for stack in stacks.stacks(pane, topology) {
            if let Some(url) = self.stack_url(stack, stacks) {
                let placement = self.placement(url);
                groups.insert(placement.group);
                auxiliary |= placement.auxiliary;
            }
        }
        (groups, auxiliary)
    }

    pub(crate) fn primary(
        &self,
        anchor: Entity,
        topology: &PlacementTopology,
        stacks: &PlacementStacks,
    ) -> Entity {
        let leaves = topology.leaves(anchor);
        leaves
            .iter()
            .copied()
            .filter(|&p| !self.pane_info(p, topology, stacks).1)
            .max_by_key(|&p| self.sequences.get(p).map_or(0, |s| s.0))
            .or_else(|| leaves.first().copied())
            .unwrap_or(anchor)
    }

    pub(super) fn destination(
        &self,
        anchor: Entity,
        url: &str,
        topology: &PlacementTopology,
        stacks: &PlacementStacks,
        fit: &SplitFit,
    ) -> (Entity, Option<PaneSplitDirection>) {
        let placement = self.placement(url);
        let leaves: Vec<_> = topology
            .leaves(anchor)
            .into_iter()
            .map(|p| {
                let (g, aux) = self.pane_info(p, topology, stacks);
                (p, g, aux, self.sequences.get(p).map_or(0, |s| s.0))
            })
            .collect();
        if let Some(&(empty, _, _, _)) = leaves.iter().find(|(_, g, _, _)| g.is_empty()) {
            return (empty, None);
        }
        if let Some(&(pane, _, _, _)) = leaves
            .iter()
            .filter(|(_, g, _, _)| g.len() == 1 && g.contains(placement.group))
            .max_by_key(|(_, _, _, seq)| *seq)
        {
            return (pane, None);
        }
        if !placement.auxiliary
            && let Some(pref) = placement.split
            && leaves
                .iter()
                .all(|(_, g, _, _)| g.iter().all(|k| pref.allowed_groups.contains(k)))
            && let Some(&(pane, _, _, _)) = leaves
                .iter()
                .filter(|(_, g, _, _)| g.len() == 1 && g.contains(pref.anchor_group))
                .max_by_key(|(_, _, _, seq)| *seq)
        {
            let dir = match pref.axis {
                PageSplitAxis::Row => PaneSplitDirection::Row,
                PageSplitAxis::Column => PaneSplitDirection::Column,
            };
            return (pane, Some(dir));
        }
        let primary = leaves
            .iter()
            .filter(|(_, _, aux, _)| !aux)
            .max_by_key(|(_, _, _, seq)| *seq)
            .or_else(|| leaves.first());
        match primary {
            Some(&(_, _, aux, _)) if placement.auxiliary && aux => (anchor, None),
            Some(&(p, _, _, _)) => (p, Some(fit.axis(p))),
            None => (anchor, Some(fit.axis(anchor))),
        }
    }
}
