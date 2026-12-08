use agent_client_protocol::schema::v1::{ContentBlock, ToolCallContent};
use bevy_ecs::prelude::Entity;
use vmux_api::session::AssistantBlock;

use super::TranscriptWriter;

impl TranscriptWriter<'_, '_> {
    pub(super) fn record_tool_content(
        &mut self,
        session: Entity,
        call_id: &str,
        content: &[ToolCallContent],
        failed: bool,
        has_raw_output: bool,
        pending: &mut Vec<AssistantBlock>,
    ) -> Vec<(String, String, Option<String>, String)> {
        let mut diffs = Vec::new();
        let mut has_terminal = false;
        let mut output = String::new();
        for item in content {
            match item {
                ToolCallContent::Diff(diff) => {
                    let path = diff.path.to_string_lossy().into_owned();
                    self.upsert_diff(
                        session,
                        call_id,
                        &path,
                        diff.old_text.clone(),
                        diff.new_text.clone(),
                        pending,
                    );
                    diffs.push((
                        call_id.to_string(),
                        path,
                        diff.old_text.clone(),
                        diff.new_text.clone(),
                    ));
                }
                ToolCallContent::Terminal(_) => has_terminal = true,
                ToolCallContent::Content(inner) => {
                    if let ContentBlock::Text(text) = &inner.content {
                        if !output.is_empty() {
                            output.push('\n');
                        }
                        output.push_str(&text.text);
                    }
                }
                _ => {}
            }
        }
        self.push_assistant_blocks(session, std::mem::take(pending));
        if !output.is_empty() {
            self.upsert_tool_result(session, call_id, output, failed);
        } else if has_terminal && !has_raw_output {
            self.upsert_tool_result(
                session,
                call_id,
                "[terminal output shown in the attached pane]".to_string(),
                failed,
            );
        }
        diffs
    }

    pub(super) fn has_text_content(content: &[ToolCallContent]) -> bool {
        for item in content {
            if let ToolCallContent::Content(inner) = item
                && let ContentBlock::Text(text) = &inner.content
                && !text.text.is_empty()
            {
                return true;
            }
        }
        false
    }

    pub(super) fn record_raw_output(
        &mut self,
        session: Entity,
        call_id: &str,
        raw_output: Option<&serde_json::Value>,
        is_error: bool,
    ) {
        let Some(raw_output) = raw_output.filter(|value| !value.is_null()) else {
            return;
        };
        let pretty =
            serde_json::to_string_pretty(raw_output).unwrap_or_else(|_| raw_output.to_string());
        self.upsert_tool_result(session, call_id, pretty, is_error);
    }
}
