use bevy_ecs::prelude::Entity;
use vmux_api::session::{AssistantBlock, Message};

use super::TranscriptWriter;

impl TranscriptWriter<'_, '_> {
    pub(super) fn upsert_diff(
        &mut self,
        session: Entity,
        call_id: &str,
        path: &str,
        old_text: Option<String>,
        new_text: String,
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
                if let AssistantBlock::Diff {
                    call_id: existing,
                    path: existing_path,
                    old_text: existing_old,
                    new_text: existing_new,
                } = block
                    && existing == call_id
                    && existing_path == path
                {
                    *existing_old = old_text;
                    *existing_new = new_text;
                    return;
                }
            }
        }
        for block in pending.iter_mut() {
            if let AssistantBlock::Diff {
                call_id: existing,
                path: existing_path,
                old_text: existing_old,
                new_text: existing_new,
            } = block
                && existing == call_id
                && existing_path == path
            {
                *existing_old = old_text;
                *existing_new = new_text;
                return;
            }
        }
        pending.push(AssistantBlock::Diff {
            call_id: call_id.to_string(),
            path: path.to_string(),
            old_text,
            new_text,
        });
    }

    pub(super) fn upsert_tool_result(
        &mut self,
        session: Entity,
        call_id: &str,
        content: String,
        is_error: bool,
    ) {
        for (_, parent, _, mut entry) in &mut self.entries {
            if parent.parent() != session {
                continue;
            }
            if let Message::ToolResult {
                call_id: existing,
                content: existing_content,
                is_error: existing_error,
            } = &mut entry.0
                && existing == call_id
            {
                *existing_content = content;
                *existing_error = is_error;
                return;
            }
        }
        self.spawn_entry(
            session,
            Message::ToolResult {
                call_id: call_id.to_string(),
                content,
                is_error,
            },
        );
    }
}
