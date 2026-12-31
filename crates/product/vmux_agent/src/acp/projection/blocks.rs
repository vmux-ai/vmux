use agent_client_protocol::schema::v1::{
    ContentBlock, PlanEntryPriority, PlanEntryStatus, SessionUpdate,
};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::protocol::{ServiceMessage, SharedEvent};
use vmux_api::session::{
    AssistantBlock, Message, PlanEntryUpdate, PlanItemPriority, PlanItemStatus, PlanStep,
};
use vmux_ecs::Order;

use super::{
    AcpMessage, AcpProjectionOrder, AcpTranscriptEntry, ApplySessionUpdate, EmitTranscriptSnapshot,
};
use crate::acp::{AcpHistoryReplay, AcpSessionShared, SessionId};

pub(super) struct BlocksPlugin;

impl Plugin for BlocksPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(apply_text_chunks)
            .add_observer(apply_plan_update);
    }
}

fn apply_text_chunks(
    trigger: On<ApplySessionUpdate>,
    sessions: Query<(&SessionId, &AcpSessionShared, &AcpHistoryReplay)>,
    mut entries: Query<(Entity, &ChildOf, &Order, &mut AcpMessage), With<AcpTranscriptEntry>>,
    mut orders: Query<&mut AcpProjectionOrder>,
    mut commands: Commands,
) {
    let session = trigger.event().session;
    let Ok((sid, shared, replay)) = sessions.get(session) else {
        return;
    };
    let latest = entries
        .iter()
        .filter(|(_, parent, _, _)| parent.parent() == session)
        .max_by_key(|(_, _, order, _)| order.0)
        .map(|(entity, ..)| entity);
    let mut spawn_entry = |message: Message| {
        let order = match orders.get_mut(session) {
            Ok(mut counter) => {
                let current = counter.0;
                counter.0 = counter.0.saturating_add(1);
                Order(current)
            }
            Err(_) => Order(0),
        };
        commands.spawn((
            AcpTranscriptEntry,
            AcpMessage(message),
            order,
            ChildOf(session),
        ));
    };
    match trigger.event().update.as_ref() {
        SessionUpdate::AgentMessageChunk(chunk) => {
            if let ContentBlock::Text(text) = &chunk.content {
                if let Some(last) = latest
                    && let Ok((_, _, _, mut entry)) = entries.get_mut(last)
                    && let Message::Assistant { blocks } = &mut entry.0
                {
                    if let Some(AssistantBlock::Text(existing)) = blocks.last_mut() {
                        existing.push_str(&text.text);
                    } else {
                        blocks.push(AssistantBlock::Text(text.text.clone()));
                    }
                } else {
                    spawn_entry(Message::Assistant {
                        blocks: vec![AssistantBlock::Text(text.text.clone())],
                    });
                }
                if !replay.active {
                    let _ =
                        shared
                            .0
                            .stream_tx
                            .send(ServiceMessage::Shared(SharedEvent::AgentDelta {
                                sid: sid.0.clone(),
                                text: text.text.clone(),
                            }));
                    commands.trigger(EmitTranscriptSnapshot { session });
                }
            }
        }
        SessionUpdate::UserMessageChunk(chunk) => {
            if let ContentBlock::Text(text) = &chunk.content {
                if let Some(last) = latest
                    && let Ok((_, _, _, mut entry)) = entries.get_mut(last)
                    && let Message::User { text: existing, .. } = &mut entry.0
                {
                    existing.push_str(&text.text);
                } else {
                    spawn_entry(Message::user(text.text.clone()));
                }
                if !replay.active {
                    commands.trigger(EmitTranscriptSnapshot { session });
                }
            }
        }
        SessionUpdate::AgentThoughtChunk(chunk) => {
            if let ContentBlock::Text(text) = &chunk.content {
                if let Some(last) = latest
                    && let Ok((_, _, _, mut entry)) = entries.get_mut(last)
                    && let Message::Assistant { blocks } = &mut entry.0
                {
                    if let Some(AssistantBlock::Thinking(existing)) = blocks.last_mut() {
                        existing.push_str(&text.text);
                    } else {
                        blocks.push(AssistantBlock::Thinking(text.text.clone()));
                    }
                } else {
                    spawn_entry(Message::Assistant {
                        blocks: vec![AssistantBlock::Thinking(text.text.clone())],
                    });
                }
                if !replay.active {
                    commands.trigger(EmitTranscriptSnapshot { session });
                }
            }
        }
        _ => {}
    }
}

fn apply_plan_update(
    trigger: On<ApplySessionUpdate>,
    sessions: Query<(&AcpSessionShared, &AcpHistoryReplay)>,
    mut entries: Query<(Entity, &ChildOf, &Order, &mut AcpMessage), With<AcpTranscriptEntry>>,
    mut orders: Query<&mut AcpProjectionOrder>,
    mut commands: Commands,
) {
    let SessionUpdate::Plan(plan) = trigger.event().update.as_ref() else {
        return;
    };
    let session = trigger.event().session;
    let Ok((shared, replay)) = sessions.get(session) else {
        return;
    };
    let mut steps = Vec::with_capacity(plan.entries.len());
    let mut plan_entries = Vec::with_capacity(plan.entries.len());
    for entry in &plan.entries {
        let (status, item_status) = match entry.status {
            PlanEntryStatus::InProgress => ("in_progress", PlanItemStatus::InProgress),
            PlanEntryStatus::Completed => ("completed", PlanItemStatus::Completed),
            _ => ("pending", PlanItemStatus::Pending),
        };
        let priority = match entry.priority {
            PlanEntryPriority::High => Some(PlanItemPriority::High),
            PlanEntryPriority::Medium => Some(PlanItemPriority::Medium),
            PlanEntryPriority::Low => Some(PlanItemPriority::Low),
            _ => None,
        };
        steps.push(PlanStep {
            content: entry.content.clone(),
            status: status.to_string(),
        });
        plan_entries.push(PlanEntryUpdate {
            content: entry.content.clone(),
            status: item_status,
            priority,
            source_item_id: None,
        });
    }
    let latest_user = entries
        .iter()
        .filter(|(_, p, _, e)| p.parent() == session && matches!(e.0, Message::User { .. }))
        .map(|(_, _, o, _)| o.0)
        .max();
    let target = entries
        .iter()
        .filter(|(_, p, o, e)| {
            p.parent() == session
                && latest_user.is_none_or(|u| o.0 > u)
                && matches!(&e.0, Message::Assistant { blocks } if blocks.iter().any(|b| matches!(b, AssistantBlock::Plan { .. })))
        })
        .max_by_key(|(_, _, o, _)| o.0)
        .map(|(entity, ..)| entity);
    if let Some(entity) = target
        && let Ok((_, _, _, mut entry)) = entries.get_mut(entity)
        && let Message::Assistant { blocks } = &mut entry.0
        && let Some(AssistantBlock::Plan { steps: existing }) = blocks
            .iter_mut()
            .find(|b| matches!(b, AssistantBlock::Plan { .. }))
    {
        *existing = steps;
    } else {
        let latest = entries
            .iter()
            .filter(|(_, parent, _, _)| parent.parent() == session)
            .max_by_key(|(_, _, order, _)| order.0)
            .map(|(entity, ..)| entity);
        if let Some(last) = latest
            && let Ok((_, _, _, mut entry)) = entries.get_mut(last)
            && let Message::Assistant { blocks } = &mut entry.0
        {
            blocks.push(AssistantBlock::Plan { steps });
        } else {
            let order = match orders.get_mut(session) {
                Ok(mut counter) => {
                    let current = counter.0;
                    counter.0 = counter.0.saturating_add(1);
                    Order(current)
                }
                Err(_) => Order(0),
            };
            commands.spawn((
                AcpTranscriptEntry,
                AcpMessage(Message::Assistant {
                    blocks: vec![AssistantBlock::Plan { steps }],
                }),
                order,
                ChildOf(session),
            ));
        }
    }
    let _ = shared
        .0
        .stream_tx
        .send(ServiceMessage::AcpSessionPlanUpdated {
            sid: shared.0.sid.clone(),
            generation: shared.0.events.runtime_generation,
            provider: "acp".to_string(),
            conversation_id: shared.0.sid.clone(),
            entries: plan_entries,
        });
    if !replay.active {
        commands.trigger(EmitTranscriptSnapshot { session });
    }
}
