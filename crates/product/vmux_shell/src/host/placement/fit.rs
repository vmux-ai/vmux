use bevy_ecs::prelude::*;
use vmux_api::protocol::{AgentCommandResult, AgentRequestId};
use vmux_contract::agent::{AgentCommandResponse, AgentReply};
use vmux_ecs::{
    EntityTarget, LastActivatedAt, PageMetadata, PageOpenId, PageOpenRequest, PageOpenTarget,
};

use crate::pane::{
    PaneBundle, PaneSplitBundle, PaneSplitDirection, SpawnCounter, SpawnSeq, SplitEntrance,
};
use crate::stack::{Stack, StackBundle};

use super::{CreatedStack, Pending, PreviousNavigation, Routed};

pub(super) const MIN_AUTO_SPLIT_WIDTH: f32 = 960.0;

pub(super) struct TouchPane(pub(super) Entity);

impl Command for TouchPane {
    type Out = ();

    fn apply(self, world: &mut World) {
        let mut max_seq = 0;
        for sequence in world.query::<&SpawnSeq>().iter(world) {
            max_seq = max_seq.max(sequence.0);
        }
        let next = if let Ok(mut counter) = world.query::<&mut SpawnCounter>().single_mut(world) {
            counter.0 = counter.0.max(max_seq) + 1;
            Some(counter.0)
        } else {
            None
        };
        if let Some(next) = next
            && let Ok(mut entity) = world.get_entity_mut(self.0)
        {
            entity.insert(SpawnSeq(next));
        }
    }
}

pub(super) struct SplitPane {
    pub(super) anchor: Entity,
    pub(super) target: Entity,
    pub(super) direction: PaneSplitDirection,
    pub(super) stacks: Vec<Entity>,
    pub(super) focus: bool,
    pub(super) split: bool,
    pub(super) before: bool,
}

impl Command for SplitPane {
    type Out = ();

    fn apply(self, world: &mut World) {
        let entrance = SplitEntrance {
            direction: self.direction,
            before: self.before,
        };
        if self.split {
            let activity = if self.focus {
                LastActivatedAt(vmux_ecs::UnixMillis::now().0)
            } else {
                LastActivatedAt(0)
            };
            if let Ok(mut target) = world.get_entity_mut(self.target) {
                target.insert((PaneBundle::default(), activity, entrance));
                if !self.before {
                    target.insert(ChildOf(self.anchor));
                }
            }
            if self.before
                && let Ok(mut anchor) = world.get_entity_mut(self.anchor)
            {
                anchor.insert_children(0, &[self.target]);
            }
            TouchPane(self.target).apply(world);
            return;
        }
        let now = LastActivatedAt(vmux_ecs::UnixMillis::now().0).0;
        let (existing_activity, new_activity) = if self.focus {
            (LastActivatedAt(now.saturating_sub(1)), LastActivatedAt(now))
        } else {
            (LastActivatedAt(now), LastActivatedAt(0))
        };
        let new_bundle = (
            PaneBundle::default(),
            new_activity,
            entrance,
            ChildOf(self.anchor),
        );
        let existing_bundle = (
            PaneBundle::default(),
            existing_activity,
            ChildOf(self.anchor),
        );
        let holder = if self.before {
            if let Ok(mut target) = world.get_entity_mut(self.target) {
                target.insert(new_bundle);
            }
            world.spawn(existing_bundle).id()
        } else {
            let existing = world.spawn(existing_bundle).id();
            if let Ok(mut target) = world.get_entity_mut(self.target) {
                target.insert(new_bundle);
            }
            existing
        };
        for tab in self.stacks {
            if let Ok(mut entity) = world.get_entity_mut(tab) {
                entity.insert(ChildOf(holder));
            }
        }
        if let Ok(mut anchor) = world.get_entity_mut(self.anchor) {
            anchor.insert(PaneSplitBundle::from(self.direction));
        }
        TouchPane(holder).apply(world);
        TouchPane(self.target).apply(world);
    }
}

pub(super) struct FinishOpen {
    pub(super) operation: Entity,
    pub(super) request_id: Option<[u8; 16]>,
    pub(super) error: Option<&'static str>,
    pub(super) focus: Option<(Entity, Entity, Option<Entity>)>,
}

impl Command for FinishOpen {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Some((stack, pane, tab)) = self.focus {
            let now = LastActivatedAt(vmux_ecs::UnixMillis::now().0);
            for entity in [Some(stack), Some(pane), tab].into_iter().flatten() {
                if let Ok(mut target) = world.get_entity_mut(entity) {
                    target.insert(now);
                }
            }
        }
        if let Some(id) = self.request_id {
            let reply = AgentReply {
                request_id: AgentRequestId(id),
            };
            world.write_message(match self.error {
                Some(message) => {
                    AgentCommandResponse::from((reply, AgentCommandResult::Error(message.into())))
                }
                None => AgentCommandResponse::from(reply),
            });
        }
        if let Ok(entity) = world.get_entity_mut(self.operation) {
            entity.despawn();
        }
    }
}

pub(super) struct RouteOpen {
    pub(super) operation: Entity,
    pub(super) stack: Entity,
    pub(super) previous_navigation: Option<PageOpenId>,
    pub(super) created: bool,
    pub(super) new_stack: Option<(Entity, bool)>,
    pub(super) focus: Option<(Entity, Option<Entity>)>,
    pub(super) request: Option<(String, Option<[u8; 16]>)>,
}

impl Command for RouteOpen {
    type Out = ();

    fn apply(self, world: &mut World) {
        if let Some((pane, focus)) = self.new_stack
            && let Ok(mut target) = world.get_entity_mut(self.stack)
        {
            let activity = if focus {
                LastActivatedAt(vmux_ecs::UnixMillis::now().0)
            } else {
                LastActivatedAt(0)
            };
            let url = self
                .request
                .as_ref()
                .map(|(u, _)| u.clone())
                .unwrap_or_default();
            target
                .insert((StackBundle::default(), activity, ChildOf(pane)))
                .insert(PageMetadata {
                    url,
                    ..Default::default()
                });
        }
        if let Some((pane, tab)) = self.focus {
            let now = LastActivatedAt(vmux_ecs::UnixMillis::now().0);
            for entity in [Some(self.stack), Some(pane), tab].into_iter().flatten() {
                if let Ok(mut target) = world.get_entity_mut(entity) {
                    target.insert(now);
                }
            }
        }
        if let Some((url, request_id)) = self.request {
            world.write_message(PageOpenRequest {
                target: PageOpenTarget::Stack(self.stack),
                url,
                request_id,
            });
        }
        let stale: Vec<Entity> = world
            .query_filtered::<(Entity, &EntityTarget<Stack>), With<Routed>>()
            .iter(world)
            .filter_map(|(previous, target)| {
                (previous != self.operation && Entity::from(*target) == self.stack)
                    .then_some(previous)
            })
            .collect();
        for previous in stale {
            if let Ok(entity) = world.get_entity_mut(previous) {
                entity.despawn();
            }
        }
        if let Ok(mut entity) = world.get_entity_mut(self.operation) {
            entity.remove::<Pending>().insert((
                EntityTarget::<Stack>::new(self.stack),
                PreviousNavigation(self.previous_navigation),
                Routed,
            ));
            if self.created {
                entity.insert(CreatedStack);
            }
        }
    }
}
