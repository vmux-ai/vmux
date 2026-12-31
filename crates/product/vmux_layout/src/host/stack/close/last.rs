use bevy_ecs::prelude::*;
use vmux_contract::EffectiveStartupUrl;
use vmux_ecs::page::{PageManifest, ResolvedStartupPageUrl, StartupPage};
use vmux_ecs::{LastActivatedAt, PageOpenRequest, PageOpenTarget};

use crate::page_context::PendingWorkspaceSelection;
use crate::presentation::{Retiring, Transition};
use crate::space::Space;
use crate::stack::{Stack, StackBundle};

pub(super) struct ActivateSuccessor {
    pub(super) stack: Entity,
    pub(super) stacks_in_pane: Vec<Entity>,
}

impl Command for ActivateSuccessor {
    type Out = ();

    fn apply(self, world: &mut World) {
        let successor = (self
            .stacks_in_pane
            .iter()
            .filter(|&&entity| entity != self.stack)
            .filter_map(|&entity| {
                world
                    .get::<Stack>(entity)
                    .and_then(|_| world.get::<LastActivatedAt>(entity))
                    .map(|ts| (entity, *ts))
            }))
        .max_by_key(|(_, activated_at)| activated_at.0)
        .map(|(entity, _)| entity);
        let Some(successor) = successor else {
            return;
        };
        let pending = world.get::<Transition>(self.stack).cloned();
        let mut current = self.stack;
        let mut visible = self.stack;
        let mut visited = Vec::new();
        for _ in 0..32 {
            if visited.contains(&current) {
                break;
            }
            visited.push(current);
            let Some(transition) = world.get::<Transition>(current) else {
                break;
            };
            visible = transition.outgoing;
            current = transition.outgoing;
        }
        if successor == visible {
            if let Some(pending) = pending {
                for entity in &pending.retire {
                    if let Ok(mut target) = world.get_entity_mut(*entity) {
                        target.remove::<Retiring>();
                    }
                }
            }
            if let Ok(mut target) = world.get_entity_mut(successor) {
                target.insert(LastActivatedAt(vmux_ecs::UnixMillis::now().0));
            }
            if let Ok(target) = world.get_entity_mut(self.stack) {
                target.despawn();
            }
            return;
        }
        if let Ok(mut target) = world.get_entity_mut(self.stack) {
            target.insert(Retiring);
        }
        if let Ok(mut target) = world.get_entity_mut(successor) {
            target.insert((
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                Transition::from((visible, self.stack, pending.as_ref())),
            ));
        }
    }
}

pub(super) struct ReplaceLeafStack {
    pub(super) leaf: Entity,
    pub(super) stack: Entity,
    pub(super) tab: Entity,
    pub(super) retire_siblings: Vec<Entity>,
}

impl Command for ReplaceLeafStack {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut visible = self.stack;
        let mut visited = Vec::new();
        for _ in 0..32 {
            if visited.contains(&visible) {
                break;
            }
            visited.push(visible);
            let Some(step) = world.get::<Transition>(visible) else {
                break;
            };
            visible = step.outgoing;
        }
        let pending = world.get::<Transition>(self.stack).cloned();
        let startup = world
            .query_filtered::<&PageManifest, With<StartupPage>>()
            .single(world)
            .ok()
            .cloned();
        let mut current = self.stack;
        let mut space_url = None;
        loop {
            if world.get::<Space>(current).is_some()
                && let Some(url) = world.get::<EffectiveStartupUrl>(current)
            {
                space_url = Some(url.0.clone());
                break;
            }
            let Some(parent) = world.get::<ChildOf>(current) else {
                break;
            };
            current = parent.parent();
        }
        let url = ResolvedStartupPageUrl::from((startup.as_ref(), space_url.as_deref())).0;
        if let Ok(mut stack) = world.get_entity_mut(self.stack) {
            stack.insert(Retiring);
        }
        if let Ok(mut tab) = world.get_entity_mut(self.tab) {
            tab.remove::<PendingWorkspaceSelection>();
        }
        let mut transition = Transition::from((visible, self.stack, pending.as_ref()));
        for sibling in self.retire_siblings {
            if let Ok(mut entity) = world.get_entity_mut(sibling) {
                entity.insert(Retiring);
            }
            transition = Transition::from((transition, sibling));
        }
        let replacement = world
            .spawn((
                StackBundle::default(),
                LastActivatedAt(vmux_ecs::UnixMillis::now().0),
                transition,
                ChildOf(self.leaf),
            ))
            .id();
        world.write_message(PageOpenRequest {
            target: PageOpenTarget::Stack(replacement),
            url,
            request_id: None,
        });
    }
}
