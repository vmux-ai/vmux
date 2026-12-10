use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use vmux_api::protocol::AgentAttachment;
use vmux_ecs::{Order, PendingPrompt, PendingPromptAttachments};

use crate::Session;

pub struct QueuePlugin;

impl Plugin for QueuePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(enqueue).add_observer(remove);
    }
}

#[derive(Component, Debug, Default)]
pub struct PromptQueue {
    pub paused: bool,
    pub flush_pending: bool,
    next_id: u64,
    next_order: u32,
    revision: u64,
    root: Option<Entity>,
}

struct PromptQueueMut<'a>(&'a mut PromptQueue);

impl PromptQueueMut<'_> {
    fn changed(self) {
        self.0.revision = self.0.revision.wrapping_add(1);
    }
}

#[derive(Component)]
struct Root;

#[derive(Component)]
pub struct QueuedPrompt {
    consumed: bool,
    echoed: bool,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueuedPromptId(pub u64);

#[derive(EntityEvent)]
struct Enqueue {
    #[event_target]
    session: Entity,
    text: String,
    attachments: Vec<AgentAttachment>,
    echoed: bool,
}

impl Command for Enqueue {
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

fn enqueue(
    event: On<Enqueue>,
    sessions: Query<(), With<Session>>,
    mut queues: Query<&mut PromptQueue>,
    roots: Query<&ChildOf, With<Root>>,
    mut items: Query<(Entity, &ChildOf, &QueuedPrompt, &mut Order)>,
    mut commands: Commands,
) {
    if !sessions.contains(event.session) {
        return;
    }
    let Ok(mut queue) = queues.get_mut(event.session) else {
        return;
    };
    let root = match queue.root {
        Some(root)
            if roots
                .get(root)
                .is_ok_and(|parent| parent.parent() == event.session) =>
        {
            root
        }
        _ => {
            let root = commands.spawn((Root, ChildOf(event.session))).id();
            queue.root = Some(root);
            root
        }
    };
    if queue.next_order == u32::MAX {
        let mut ordered = Vec::new();
        for (entity, parent, item, order) in &items {
            if parent.parent() == root && !item.consumed {
                ordered.push((order.0, entity));
            }
        }
        ordered.sort_unstable_by_key(|(order, _)| *order);
        let Ok(next_order) = u32::try_from(ordered.len()) else {
            return;
        };
        if next_order == u32::MAX {
            return;
        }
        for (index, (_, entity)) in ordered.into_iter().enumerate() {
            if let Ok((_, _, _, mut order)) = items.get_mut(entity) {
                order.0 = index as u32;
            }
        }
        queue.next_order = next_order;
    }
    let id = queue.next_id;
    let order = queue.next_order;
    queue.next_id = queue.next_id.wrapping_add(1);
    queue.next_order += 1;
    queue.paused = false;
    PromptQueueMut(&mut queue).changed();
    commands.spawn((
        ChildOf(root),
        QueuedPrompt {
            consumed: false,
            echoed: event.echoed,
        },
        QueuedPromptId(id),
        Order(order),
        PendingPrompt(event.text.clone()),
        PendingPromptAttachments(event.attachments.clone()),
    ));
}

fn remove(
    event: On<Remove<PromptQueue>>,
    roots: Query<(Entity, &ChildOf), With<Root>>,
    mut commands: Commands,
) {
    for (entity, parent) in &roots {
        if parent.parent() == event.entity {
            commands.entity(entity).try_despawn();
        }
    }
}

#[derive(SystemParam)]
pub struct QueuedPrompts<'w, 's> {
    queues: Query<'w, 's, &'static mut PromptQueue>,
    sessions: Query<'w, 's, (), With<Session>>,
    roots: Query<'w, 's, &'static ChildOf, With<Root>>,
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

impl QueuedPrompts<'_, '_> {
    pub fn enqueue(
        &mut self,
        session: Entity,
        text: String,
        attachments: Vec<AgentAttachment>,
        echoed: bool,
    ) {
        if !self.sessions.contains(session) {
            return;
        }
        self.commands.queue(Enqueue {
            session,
            text,
            attachments,
            echoed,
        });
    }

    pub fn ready(&self, session: Entity, idle: bool) -> bool {
        idle && self.queues.get(session).is_ok_and(|queue| !queue.paused) && !self.empty(session)
    }

    pub fn empty(&self, session: Entity) -> bool {
        let Some(root) = self.root(session) else {
            return true;
        };
        for (_, parent, _, item, _, _, _) in &self.items {
            if parent.parent() == root && !item.consumed {
                return false;
            }
        }
        true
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
        PromptQueueMut(&mut queue).changed();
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
            PromptQueueMut(&mut queue).changed();
        }
    }

    pub fn resume(&mut self, session: Entity) {
        if let Ok(mut queue) = self.queues.get_mut(session) {
            queue.paused = false;
            queue.flush_pending = false;
            PromptQueueMut(&mut queue).changed();
        }
    }

    pub fn clear(&mut self, session: Entity) {
        let Some(root) = self.root(session) else {
            return;
        };
        for (entity, parent, _, mut item, _, _, _) in &mut self.items {
            if parent.parent() == root && !item.consumed {
                item.consumed = true;
                self.commands.entity(entity).despawn();
            }
        }
        self.resume(session);
    }

    pub fn remove(&mut self, session: Entity, id: u64) -> bool {
        let Some(root) = self.root(session) else {
            return false;
        };
        let removed = PromptItems {
            queues: &mut self.queues,
            items: &mut self.items,
            commands: &mut self.commands,
        }
        .remove(root, id);
        if !removed {
            return false;
        }
        if self.empty(session) {
            self.resume(session);
        } else if let Ok(mut queue) = self.queues.get_mut(session) {
            PromptQueueMut(&mut queue).changed();
        }
        true
    }

    pub fn take_next(&mut self, session: Entity) -> Option<(u64, String, Vec<AgentAttachment>)> {
        let root = self.root(session)?;
        PromptItems {
            queues: &mut self.queues,
            items: &mut self.items,
            commands: &mut self.commands,
        }
        .take_next(session, root)
    }

    fn root(&self, session: Entity) -> Option<Entity> {
        let root = self.queues.get(session).ok()?.root?;
        let parent = self.roots.get(root).ok()?;
        (parent.parent() == session).then_some(root)
    }
}

type PromptItemQuery<'w, 's> = Query<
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
>;

struct PromptItems<'a, 'w, 's> {
    queues: &'a mut Query<'w, 's, &'static mut PromptQueue>,
    items: &'a mut PromptItemQuery<'w, 's>,
    commands: &'a mut Commands<'w, 's>,
}

impl PromptItems<'_, '_, '_> {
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
        PromptQueueMut(&mut queue).changed();
        Some((first, text, attachments))
    }
}

#[derive(SystemParam)]
pub struct QueuedPromptReads<'w, 's> {
    queues: Query<'w, 's, &'static PromptQueue>,
    roots: Query<'w, 's, &'static ChildOf, With<Root>>,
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

    fn root(&self, session: Entity) -> Option<Entity> {
        let root = self.queues.get(session).ok()?.root?;
        let parent = self.roots.get(root).ok()?;
        (parent.parent() == session).then_some(root)
    }
}

#[cfg(test)]
mod tests;
