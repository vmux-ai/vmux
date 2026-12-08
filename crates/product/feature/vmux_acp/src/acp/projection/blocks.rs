use agent_client_protocol::schema::v1::{Plan, PlanEntryStatus};
use bevy_ecs::prelude::Entity;
use vmux_api::session::{AssistantBlock, Message, PlanStep};

use super::TranscriptWriter;

impl TranscriptWriter<'_, '_> {
    pub(super) fn append_user_chunk(&mut self, session: Entity, text: &str) {
        if let Some(last) = self.last_entry(session)
            && let Ok((_, _, _, mut entry)) = self.entries.get_mut(last)
            && let Message::User { text: existing, .. } = &mut entry.0
        {
            existing.push_str(text);
            return;
        }
        self.spawn_entry(session, Message::user(text.to_string()));
    }

    pub(super) fn upsert_plan(&mut self, session: Entity, plan: Plan) {
        let mut steps = Vec::with_capacity(plan.entries.len());
        for entry in &plan.entries {
            let status = match entry.status {
                PlanEntryStatus::InProgress => "in_progress",
                PlanEntryStatus::Completed => "completed",
                _ => "pending",
            };
            steps.push(PlanStep {
                content: entry.content.clone(),
                status: status.to_string(),
            });
        }
        let latest_user = self
            .entries
            .iter()
            .filter(|(_, p, _, e)| p.parent() == session && matches!(e.0, Message::User { .. }))
            .map(|(_, _, o, _)| o.0)
            .max();
        let target = self
            .entries
            .iter()
            .filter(|(_, p, o, e)| {
                p.parent() == session
                    && latest_user.is_none_or(|u| o.0 > u)
                    && matches!(&e.0, Message::Assistant { blocks } if blocks.iter().any(|b| matches!(b, AssistantBlock::Plan { .. })))
            })
            .max_by_key(|(_, _, o, _)| o.0)
            .map(|(entity, _, _, _)| entity);
        if let Some(entity) = target
            && let Ok((_, _, _, mut entry)) = self.entries.get_mut(entity)
            && let Message::Assistant { blocks } = &mut entry.0
            && let Some(AssistantBlock::Plan { steps: existing }) = blocks
                .iter_mut()
                .find(|b| matches!(b, AssistantBlock::Plan { .. }))
        {
            *existing = steps;
            return;
        }
        self.push_assistant_block(session, AssistantBlock::Plan { steps });
    }

    pub(super) fn upsert_tool_use(
        &mut self,
        session: Entity,
        call_id: &str,
        name: &str,
        args: &str,
        kind: Option<vmux_api::session::ToolKind>,
        pending: &mut Vec<AssistantBlock>,
    ) {
        for (_, parent, _, mut entry) in &mut self.entries {
            if parent.parent() != session {
                continue;
            }
            let Message::Assistant { blocks } = &mut entry.0 else {
                continue;
            };
            for block in blocks.iter_mut() {
                if let AssistantBlock::ToolUse {
                    call_id: existing,
                    name: existing_name,
                    args: existing_args,
                    kind: existing_kind,
                    ..
                } = block
                    && existing == call_id
                {
                    if !name.is_empty() {
                        *existing_name = name.to_string();
                    }
                    if args != "{}" {
                        *existing_args = args.to_string();
                    }
                    if kind.is_some() {
                        *existing_kind = kind;
                    }
                    return;
                }
            }
        }
        pending.push(AssistantBlock::ToolUse {
            call_id: call_id.to_string(),
            name: name.to_string(),
            args: args.to_string(),
            parent_call_id: None,
            kind,
        });
    }
}
