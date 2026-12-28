use agent_client_protocol::schema::v1::{SessionUpdate, ToolCallStatus};
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::session::{AssistantBlock, Message, ToolKind as SessionToolKind};
use vmux_ecs::Order;

use super::{
    AcpMessage, AcpProjectionOrder, AcpToolInput, AcpTranscriptEntry, ApplySessionUpdate,
    EmitProposedDiff, EmitTranscriptSnapshot, MappedToolKind, ParsedToolContent,
};
use crate::acp::AcpHistoryReplay;

pub(super) struct ToolCallPlugin;

impl Plugin for ToolCallPlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(extract)
            .add_observer(upsert_tool_use)
            .add_observer(upsert_diffs)
            .add_observer(upsert_result);
    }
}

#[derive(EntityEvent)]
struct ApplyToolProjection {
    #[event_target]
    session: Entity,
    call_id: String,
    title: String,
    args: String,
    kind: Option<SessionToolKind>,
    diffs: Vec<(String, Option<String>, String)>,
    result_text: Option<String>,
    failed: bool,
    replay_active: bool,
}

#[derive(EntityEvent)]
struct ApplyToolFollowup {
    #[event_target]
    session: Entity,
    call_id: String,
    diffs: Vec<(String, Option<String>, String)>,
    result_text: Option<String>,
    failed: bool,
    replay_active: bool,
}

fn extract(
    trigger: On<ApplySessionUpdate>,
    sessions: Query<&AcpHistoryReplay>,
    mut commands: Commands,
) {
    let session = trigger.event().session;
    let Ok(replay) = sessions.get(session) else {
        return;
    };
    let projection = match trigger.event().update.as_ref() {
        SessionUpdate::ToolCall(tc) => {
            let parsed = ParsedToolContent::from(tc.content.as_slice());
            let failed = matches!(tc.status, ToolCallStatus::Failed);
            let has_raw = tc.raw_output.as_ref().is_some_and(|v| !v.is_null());
            let result_text = if !parsed.output.is_empty() {
                Some(parsed.output)
            } else if parsed.has_terminal && !has_raw {
                Some("[terminal output shown in the attached pane]".to_string())
            } else if !parsed.has_text {
                tc.raw_output.as_ref().filter(|v| !v.is_null()).map(|raw| {
                    serde_json::to_string_pretty(raw).unwrap_or_else(|_| raw.to_string())
                })
            } else {
                None
            };
            ApplyToolProjection {
                session,
                call_id: tc.tool_call_id.to_string(),
                title: tc.title.clone(),
                args: String::from(AcpToolInput(tc.raw_input.as_ref())),
                kind: Some(MappedToolKind::from(tc.kind).0),
                diffs: parsed.diffs,
                result_text,
                failed,
                replay_active: replay.active,
            }
        }
        SessionUpdate::ToolCallUpdate(update) => {
            let failed = matches!(update.fields.status, Some(ToolCallStatus::Failed));
            let has_raw = update
                .fields
                .raw_output
                .as_ref()
                .is_some_and(|v| !v.is_null());
            let mut diffs = Vec::new();
            let result_text = if let Some(content) = &update.fields.content {
                let parsed = ParsedToolContent::from(content.as_slice());
                diffs = parsed.diffs;
                if !parsed.output.is_empty() {
                    Some(parsed.output)
                } else if parsed.has_terminal && !has_raw {
                    Some("[terminal output shown in the attached pane]".to_string())
                } else if !parsed.has_text {
                    update
                        .fields
                        .raw_output
                        .as_ref()
                        .filter(|v| !v.is_null())
                        .map(|raw| {
                            serde_json::to_string_pretty(raw).unwrap_or_else(|_| raw.to_string())
                        })
                } else {
                    None
                }
            } else if matches!(
                update.fields.status,
                Some(ToolCallStatus::Completed | ToolCallStatus::Failed)
            ) {
                update
                    .fields
                    .raw_output
                    .as_ref()
                    .filter(|v| !v.is_null())
                    .map(|raw| {
                        serde_json::to_string_pretty(raw).unwrap_or_else(|_| raw.to_string())
                    })
            } else {
                None
            };
            ApplyToolProjection {
                session,
                call_id: update.tool_call_id.to_string(),
                title: update.fields.title.clone().unwrap_or_default(),
                args: String::from(AcpToolInput(update.fields.raw_input.as_ref())),
                kind: update.fields.kind.map(|k| MappedToolKind::from(k).0),
                diffs,
                result_text,
                failed,
                replay_active: replay.active,
            }
        }
        _ => return,
    };
    commands.trigger(projection);
}

fn upsert_tool_use(
    trigger: On<ApplyToolProjection>,
    mut entries: Query<(Entity, &ChildOf, &Order, &mut AcpMessage), With<AcpTranscriptEntry>>,
    mut orders: Query<&mut AcpProjectionOrder>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let (session, call) = (event.session, &event.call_id);
    let mut found = false;
    for (_, parent, _, mut entry) in &mut entries {
        if parent.parent() != session {
            continue;
        }
        let Message::Assistant { blocks } = &mut entry.0 else {
            continue;
        };
        let Some(AssistantBlock::ToolUse {
            name, args, kind, ..
        }) = blocks
            .iter_mut()
            .find(|b| matches!(b, AssistantBlock::ToolUse { call_id, .. } if call_id == call))
        else {
            continue;
        };
        if !event.title.is_empty() {
            *name = event.title.clone();
        }
        if event.args != "{}" {
            *args = event.args.clone();
        }
        if event.kind.is_some() {
            *kind = event.kind;
        }
        found = true;
        break;
    }
    if !found {
        let block = AssistantBlock::ToolUse {
            call_id: call.clone(),
            name: event.title.clone(),
            args: event.args.clone(),
            parent_call_id: None,
            kind: event.kind,
        };
        let latest = entries
            .iter()
            .filter(|(_, p, _, _)| p.parent() == session)
            .max_by_key(|(_, _, order, _)| order.0)
            .map(|(entity, ..)| entity);
        if let Some(last) = latest
            && let Ok((_, _, _, mut entry)) = entries.get_mut(last)
            && let Message::Assistant { blocks } = &mut entry.0
        {
            blocks.push(block);
        } else {
            let order = orders.get_mut(session).map_or(Order(0), |mut c| {
                let current = c.0;
                c.0 = c.0.saturating_add(1);
                Order(current)
            });
            commands.spawn((
                AcpTranscriptEntry,
                AcpMessage(Message::Assistant {
                    blocks: vec![block],
                }),
                order,
                ChildOf(session),
            ));
        }
    }
    commands.trigger(ApplyToolFollowup {
        session,
        call_id: call.clone(),
        diffs: event.diffs.clone(),
        result_text: event.result_text.clone(),
        failed: event.failed,
        replay_active: event.replay_active,
    });
}

fn upsert_diffs(
    trigger: On<ApplyToolFollowup>,
    mut entries: Query<(Entity, &ChildOf, &Order, &mut AcpMessage), With<AcpTranscriptEntry>>,
    mut orders: Query<&mut AcpProjectionOrder>,
    mut commands: Commands,
) {
    let event = trigger.event();
    if event.diffs.is_empty() {
        return;
    }
    let (session, call) = (event.session, &event.call_id);
    let mut diffs: Vec<(&str, &Option<String>, &str)> = Vec::new();
    for (path, old_text, new_text) in &event.diffs {
        if let Some(slot) = diffs.iter_mut().find(|(p, ..)| *p == path) {
            *slot = (path, old_text, new_text);
        } else {
            diffs.push((path, old_text, new_text));
        }
    }
    let mut pending = Vec::new();
    for (path, old_text, new_text) in diffs {
        let mut updated = false;
        for (_, parent, _, mut entry) in &mut entries {
            if parent.parent() == session
                && let Message::Assistant { blocks } = &mut entry.0
                && let Some(AssistantBlock::Diff {
                    old_text: o,
                    new_text: n,
                    ..
                }) = blocks.iter_mut().find(|b| {
                    matches!(b, AssistantBlock::Diff { call_id, path: p, .. } if call_id == call && p == path)
                })
            {
                (*o, *n, updated) = (old_text.clone(), new_text.to_string(), true);
                break;
            }
        }
        if !updated {
            pending.push(AssistantBlock::Diff {
                call_id: call.clone(),
                path: path.to_string(),
                old_text: old_text.clone(),
                new_text: new_text.to_string(),
            });
        }
    }
    if pending.is_empty() {
        return;
    }
    let latest = entries
        .iter()
        .filter(|(_, p, _, _)| p.parent() == session)
        .max_by_key(|(_, _, order, _)| order.0)
        .map(|(entity, ..)| entity);
    if let Some(last) = latest
        && let Ok((_, _, _, mut entry)) = entries.get_mut(last)
        && let Message::Assistant { blocks } = &mut entry.0
    {
        blocks.extend(pending);
    } else {
        let order = orders.get_mut(session).map_or(Order(0), |mut c| {
            let current = c.0;
            c.0 = c.0.saturating_add(1);
            Order(current)
        });
        commands.spawn((
            AcpTranscriptEntry,
            AcpMessage(Message::Assistant { blocks: pending }),
            order,
            ChildOf(session),
        ));
    }
}

fn upsert_result(
    trigger: On<ApplyToolFollowup>,
    mut entries: Query<(&ChildOf, &mut AcpMessage), With<AcpTranscriptEntry>>,
    mut orders: Query<&mut AcpProjectionOrder>,
    mut commands: Commands,
) {
    let event = trigger.event();
    let session = event.session;
    if let Some(content) = &event.result_text {
        let mut updated = false;
        for (parent, mut entry) in &mut entries {
            if parent.parent() == session
                && let Message::ToolResult {
                    call_id: existing,
                    content: existing_content,
                    is_error: existing_error,
                } = &mut entry.0
                && existing == &event.call_id
            {
                *existing_content = content.clone();
                *existing_error = event.failed;
                updated = true;
                break;
            }
        }
        if !updated {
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
                AcpMessage(Message::ToolResult {
                    call_id: event.call_id.clone(),
                    content: content.clone(),
                    is_error: event.failed,
                }),
                order,
                ChildOf(session),
            ));
        }
    }
    if !event.replay_active {
        commands.trigger(EmitTranscriptSnapshot { session });
        for (path, old_text, new_text) in &event.diffs {
            commands.trigger(EmitProposedDiff {
                session,
                call_id: event.call_id.clone(),
                path: path.clone(),
                old_text: old_text.clone(),
                new_text: new_text.clone(),
            });
        }
    }
}
