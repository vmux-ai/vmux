use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::AgentAttachment;

use super::model::Session;
use vmux_ecs::Order;

use crate::{PendingPrompt, PendingPromptAttachments};

#[derive(Component, Debug, Default)]
pub struct PromptQueue {
    pub paused: bool,
    pub flush_pending: bool,
    pub next_id: u64,
    pub next_order: u32,
    pub revision: u64,
    pub root: Option<Entity>,
}

#[derive(Component)]
pub struct QueueRoot;

#[derive(Component)]
pub struct QueuedPrompt {
    pub consumed: bool,
    pub echoed: bool,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueuedPromptId(pub u64);

#[derive(EntityEvent)]
pub struct EnqueuePrompt {
    #[event_target]
    pub session: Entity,
    pub text: String,
    pub attachments: Vec<AgentAttachment>,
    pub echoed: bool,
}

impl Command for EnqueuePrompt {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Ok(mut entity) = world.get_entity_mut(self.session) else {
            return;
        };
        entity.entry::<PromptQueue>().or_default();
        world.trigger(self);
        world.flush();
    }
}

#[derive(SystemParam)]
pub struct QueuedPrompts<'w, 's> {
    queues: Query<'w, 's, &'static mut PromptQueue>,
    sessions: Query<'w, 's, (), With<Session>>,
    roots: Query<'w, 's, &'static ChildOf, With<QueueRoot>>,
    items: Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static QueuedPromptId,
            &'static mut QueuedPrompt,
            &'static Order,
            &'static PendingPrompt,
            &'static PendingPromptAttachments,
        ),
    >,
    commands: Commands<'w, 's>,
}

impl<'w, 's> QueuedPrompts<'w, 's> {
    pub fn enqueue(
        &mut self,
        session: Entity,
        text: String,
        attachments: Vec<AgentAttachment>,
        echoed: bool,
    ) {
        if self.sessions.contains(session) {
            self.commands.queue(EnqueuePrompt {
                session,
                text,
                attachments,
                echoed,
            });
        }
    }

    pub fn ready(&self, session: Entity, idle: bool) -> bool {
        idle && self.queues.get(session).is_ok_and(|queue| !queue.paused) && !self.empty(session)
    }

    pub fn empty(&self, session: Entity) -> bool {
        self.root(session).is_none_or(|root| {
            !self
                .items
                .iter()
                .any(|(_, parent, _, item, ..)| parent.parent() == root && !item.consumed)
        })
    }

    pub fn request_flush(&mut self, session: Entity) -> bool {
        if self.empty(session) {
            return false;
        }
        let Ok(mut queue) = self.queues.get_mut(session) else {
            return false;
        };
        queue.paused = false;
        queue.flush_pending = true;
        queue.revision = queue.revision.wrapping_add(1);
        true
    }

    pub fn flush_pending(&self, session: Entity) -> bool {
        self.queues
            .get(session)
            .is_ok_and(|queue| queue.flush_pending)
    }

    pub fn cancel_flush(&mut self, session: Entity) {
        if let Ok(mut queue) = self.queues.get_mut(session) {
            queue.flush_pending = false;
            queue.revision = queue.revision.wrapping_add(1);
        }
    }

    pub fn resume(&mut self, session: Entity) {
        if let Ok(mut queue) = self.queues.get_mut(session) {
            queue.paused = false;
            queue.flush_pending = false;
            queue.revision = queue.revision.wrapping_add(1);
        }
    }

    pub fn clear(&mut self, session: Entity) {
        if let Some(root) = self.root(session) {
            self.items().clear(root);
            self.resume(session);
        }
    }

    pub fn remove(&mut self, session: Entity, id: u64) -> bool {
        let Some(root) = self.root(session) else {
            return false;
        };
        if !self.items().remove(root, id) {
            return false;
        }
        if self.empty(session) {
            self.resume(session);
        } else if let Ok(mut queue) = self.queues.get_mut(session) {
            queue.revision = queue.revision.wrapping_add(1);
        }
        true
    }

    pub fn take_next(&mut self, session: Entity) -> Option<(u64, String, Vec<AgentAttachment>)> {
        let root = self.root(session)?;
        self.items().take_next(session, root)
    }

    fn items(&mut self) -> PromptItems<'_, 'w, 's> {
        PromptItems {
            queues: &mut self.queues,
            items: &mut self.items,
            commands: &mut self.commands,
        }
    }

    fn root(&self, session: Entity) -> Option<Entity> {
        let root = self.queues.get(session).ok()?.root?;
        self.roots
            .get(root)
            .ok()
            .filter(|parent| parent.parent() == session)
            .map(|_| root)
    }
}

struct PromptItems<'a, 'w, 's> {
    queues: &'a mut Query<'w, 's, &'static mut PromptQueue>,
    items: &'a mut Query<
        'w,
        's,
        (
            Entity,
            &'static ChildOf,
            &'static QueuedPromptId,
            &'static mut QueuedPrompt,
            &'static Order,
            &'static PendingPrompt,
            &'static PendingPromptAttachments,
        ),
    >,
    commands: &'a mut Commands<'w, 's>,
}

impl PromptItems<'_, '_, '_> {
    fn clear(self, root: Entity) {
        for (entity, parent, _, mut item, ..) in self.items.iter_mut() {
            if parent.parent() == root && !item.consumed {
                item.consumed = true;
                self.commands.entity(entity).despawn();
            }
        }
    }

    fn remove(self, root: Entity, id: u64) -> bool {
        for (entity, parent, candidate, mut item, _, _, _) in self.items.iter_mut() {
            if parent.parent() == root && candidate.0 == id && !item.consumed {
                item.consumed = true;
                self.commands.entity(entity).despawn();
                return true;
            }
        }
        false
    }

    fn take_next(
        self,
        session: Entity,
        root: Entity,
    ) -> Option<(u64, String, Vec<AgentAttachment>)> {
        let mut ordered = Vec::new();
        for (entity, parent, _, item, order, _, _) in self.items.iter() {
            if parent.parent() == root && !item.consumed {
                ordered.push((order.0, entity));
            }
        }
        ordered.sort_unstable_by_key(|(order, _)| *order);
        let mut queue = self.queues.get_mut(session).ok()?;
        if queue.paused {
            return None;
        }
        let flush = queue.flush_pending;
        let mut first = None;
        let mut text = String::new();
        let mut attachments = Vec::new();
        for (_, entity) in ordered {
            let Ok((_, _, id, mut item, _, body, media)) = self.items.get_mut(entity) else {
                continue;
            };
            if item.consumed {
                continue;
            }
            first.get_or_insert(id.0);
            if !text.is_empty() && !body.0.is_empty() {
                text.push_str("\n\n");
            }
            text.push_str(&body.0);
            attachments.extend(media.0.iter().cloned());
            item.consumed = true;
            self.commands.entity(entity).despawn();
            if !flush {
                break;
            }
        }
        let first = first?;
        queue.flush_pending = false;
        queue.revision = queue.revision.wrapping_add(1);
        Some((first, text, attachments))
    }
}

#[derive(SystemParam)]
pub struct QueuedPromptReads<'w, 's> {
    queues: Query<'w, 's, &'static PromptQueue>,
    roots: Query<'w, 's, &'static ChildOf, With<QueueRoot>>,
    items: Query<
        'w,
        's,
        (
            &'static ChildOf,
            &'static QueuedPromptId,
            &'static QueuedPrompt,
            &'static Order,
            &'static PendingPrompt,
            &'static PendingPromptAttachments,
        ),
    >,
}

impl QueuedPromptReads<'_, '_> {
    pub fn visible(&self, session: Entity) -> Vec<(u64, &str, &[AgentAttachment])> {
        let Some(root) = self.root(session) else {
            return Vec::new();
        };
        let mut ordered = Vec::new();
        for (parent, id, item, order, body, media) in &self.items {
            if parent.parent() == root && !item.consumed && !item.echoed {
                ordered.push((order.0, id.0, body.0.as_str(), media.0.as_slice()));
            }
        }
        ordered.sort_unstable_by_key(|(order, _, _, _)| *order);
        let mut rows = Vec::with_capacity(ordered.len());
        for (_, id, text, attachments) in ordered {
            rows.push((id, text, attachments));
        }
        rows
    }

    pub fn snapshot(&self, session: Entity) -> Vec<super::event::QueuedPromptSnapshot> {
        let mut queued = Vec::new();
        for (id, text, media) in self.visible(session) {
            let mut attachments = Vec::with_capacity(media.len());
            for attachment in media {
                attachments.push(super::event::ChatAttachment {
                    path: attachment.path.clone(),
                    name: attachment.name.clone(),
                    mime_type: attachment.mime_type.clone(),
                    size: attachment.size,
                    ..Default::default()
                });
            }
            queued.push(super::event::QueuedPromptSnapshot {
                id,
                text: text.to_string(),
                attachments,
            });
        }
        queued
    }

    fn root(&self, session: Entity) -> Option<Entity> {
        let root = self.queues.get(session).ok()?.root?;
        let parent = self.roots.get(root).ok()?;
        (parent.parent() == session).then_some(root)
    }
}
