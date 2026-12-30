use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use vmux_contract::{PendingPrompt, PendingPromptAttachments};
use vmux_ecs::Order;

pub use vmux_contract::session::queue::{
    EnqueuePrompt, PromptQueue, QueueRoot, QueuedPrompt, QueuedPromptId, QueuedPromptReads,
    QueuedPrompts,
};

use crate::Session;

pub struct QueuePlugin;

impl Plugin for QueuePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(despawn_roots).add_observer(enqueue);
    }
}

fn despawn_roots(
    removed: On<Remove<PromptQueue>>,
    roots: Query<(Entity, &ChildOf), With<QueueRoot>>,
    mut commands: Commands,
) {
    let parent_entity = removed.event_target();
    for (child, parent) in &roots {
        if parent.parent() == parent_entity {
            commands.entity(child).try_despawn();
        }
    }
}

fn enqueue(
    event: On<EnqueuePrompt>,
    sessions: Query<(), With<Session>>,
    mut queues: Query<&mut PromptQueue>,
    roots: Query<&ChildOf, With<QueueRoot>>,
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
            let root = commands.spawn((QueueRoot, ChildOf(event.session))).id();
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
    queue.revision = queue.revision.wrapping_add(1);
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

#[cfg(test)]
mod tests;
