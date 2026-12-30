use vmux_api::chat::{
    ChatActivityKind, ChatBlock, ChatSubagentSummary, ChatToolArguments, ChatToolCall,
    ChatToolChild, ChatToolChildCall, ChatToolKind, ChatTurn,
};
use vmux_api::session::ToolKind;

use super::arguments::RawToolArguments;
use super::classify::ToolClassification;
use super::paths::ToolArgumentPaths;
use super::subagent::{FallbackToolLabel, SubagentSummaryProjection};

pub(super) struct ToolCallProjection<'a> {
    pub(super) turn: &'a ChatTurn,
    pub(super) index: u32,
    pub(super) name: &'a str,
    pub(super) args: &'a str,
    pub(super) kind: Option<ToolKind>,
    pub(super) live: bool,
    pub(super) children: &'a [usize],
}

impl From<ToolCallProjection<'_>> for ChatToolCall {
    fn from(input: ToolCallProjection<'_>) -> Self {
        let classification = ToolClassification {
            kind: input.kind,
            name: input.name,
            args: input.args,
        };
        Self {
            index: input.index,
            name: input.name.to_string(),
            kind: ChatToolKind::from(classification),
            activity: ChatActivityKind::from(classification),
            fallback_label: String::from(FallbackToolLabel(input.name)),
            file_path: String::try_from(ToolArgumentPaths(input.args)).ok(),
            arguments: ChatToolArguments::from(RawToolArguments(input.args)),
            children: Vec::from(ToolChildrenProjection {
                turn: input.turn,
                indices: input.children,
            }),
            live: input.live,
        }
    }
}

struct ToolChildCallProjection<'a> {
    index: usize,
    name: &'a str,
    args: &'a str,
    kind: Option<ToolKind>,
}

impl From<ToolChildCallProjection<'_>> for ChatToolChildCall {
    fn from(input: ToolChildCallProjection<'_>) -> Self {
        let classification = ToolClassification {
            kind: input.kind,
            name: input.name,
            args: input.args,
        };
        Self {
            index: u32::try_from(input.index).unwrap_or(u32::MAX),
            name: input.name.to_string(),
            kind: ChatToolKind::from(classification),
            activity: ChatActivityKind::from(classification),
            fallback_label: String::from(FallbackToolLabel(input.name)),
            file_path: String::try_from(ToolArgumentPaths(input.args)).ok(),
            arguments: ChatToolArguments::from(RawToolArguments(input.args)),
        }
    }
}

pub(super) struct ToolChildrenProjection<'a> {
    pub(super) turn: &'a ChatTurn,
    pub(super) indices: &'a [usize],
}

impl From<ToolChildrenProjection<'_>> for Vec<ChatToolChild> {
    fn from(input: ToolChildrenProjection<'_>) -> Self {
        let mut children = Vec::new();
        for &index in input.indices {
            let block = &input.turn.blocks[index];
            match block {
                ChatBlock::ToolUse {
                    name, args, kind, ..
                } => {
                    children.push(ChatToolChild::Tool(ChatToolChildCall::from(
                        ToolChildCallProjection {
                            index,
                            name,
                            args,
                            kind: *kind,
                        },
                    )));
                }
                ChatBlock::Subagent(subagent) => {
                    children.push(ChatToolChild::Subagent(ChatSubagentSummary::from(
                        SubagentSummaryProjection { index, subagent },
                    )));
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
