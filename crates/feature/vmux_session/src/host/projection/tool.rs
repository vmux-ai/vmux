use vmux_api::chat::{ChatBlock, ChatToolCall, ChatToolChild, ChatToolChildCall, ChatTurn};

use super::ChatTurnProjection;

impl ChatTurnProjection {
    pub(super) fn project_tool(
        turn: &ChatTurn,
        index: u32,
        name: &str,
        args: &str,
        kind: Option<vmux_api::session::ToolKind>,
        live: bool,
        children: &[usize],
    ) -> ChatToolCall {
        ChatToolCall {
            index,
            name: name.to_string(),
            kind: ChatTurnProjection::classified_kind(kind, name, args),
            activity: kind
                .and_then(|kind| Self::classified_activity(kind, name))
                .unwrap_or_else(|| Self::activity_for_tool(name, args)),
            fallback_label: ChatTurnProjection::fallback_tool_label(name),
            file_path: ChatTurnProjection::tool_file_path(args),
            arguments: ChatTurnProjection::tool_arguments(args),
            children: ChatTurnProjection::tool_children(turn, children),
            live,
        }
    }

    fn project_child_tool(
        index: usize,
        name: &str,
        args: &str,
        kind: Option<vmux_api::session::ToolKind>,
    ) -> ChatToolChildCall {
        ChatToolChildCall {
            index: u32::try_from(index).unwrap_or(u32::MAX),
            name: name.to_string(),
            kind: ChatTurnProjection::classified_kind(kind, name, args),
            activity: kind
                .and_then(|kind| Self::classified_activity(kind, name))
                .unwrap_or_else(|| Self::activity_for_tool(name, args)),
            fallback_label: ChatTurnProjection::fallback_tool_label(name),
            file_path: ChatTurnProjection::tool_file_path(args),
            arguments: ChatTurnProjection::tool_arguments(args),
        }
    }

    pub(super) fn tool_children(turn: &ChatTurn, indices: &[usize]) -> Vec<ChatToolChild> {
        let mut children = Vec::new();
        for &index in indices {
            let block = &turn.blocks[index];
            match block {
                ChatBlock::ToolUse {
                    name, args, kind, ..
                } => {
                    children.push(ChatToolChild::Tool(ChatTurnProjection::project_child_tool(
                        index, name, args, *kind,
                    )));
                }
                ChatBlock::Subagent(subagent) => {
                    children.push(ChatToolChild::Subagent(
                        ChatTurnProjection::project_subagent_summary(index, subagent),
                    ));
                }
                ChatBlock::ToolResult {
                    content, is_error, ..
                } => children.push(ChatToolChild::Result {
                    index: u32::try_from(index).unwrap_or(u32::MAX),
                    content: content.clone(),
                    is_error: *is_error,
                }),
                _ => {}
            }
        }
        children
    }
}
