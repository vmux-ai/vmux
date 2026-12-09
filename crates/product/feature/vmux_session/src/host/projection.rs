use std::collections::HashMap;
use vmux_api::chat::{ChatActivityKind, ChatBlock, ChatItem, ChatPlanItem, ChatTurn, ChatTurnRow};
use vmux_ui::LanguageIconPath;

mod arguments;
mod classify;
mod kind;
mod paths;
mod subagent;
mod tool;

pub(super) struct ChatTurnProjection;

impl ChatTurnProjection {
    pub(super) fn apply(turn: &mut ChatTurn) {
        let mut copy_text = Vec::new();
        let mut active_subagents = 0u32;
        let mut active_tasks = 0u32;
        for block in &turn.blocks {
            match block {
                ChatBlock::Text(text) if !text.is_empty() => copy_text.push(text.as_str()),
                ChatBlock::Subagent(subagent) if subagent.status == "in_progress" => {
                    active_subagents = active_subagents.saturating_add(1);
                }
                ChatBlock::Plan { steps } => {
                    for step in steps {
                        if step.status != "completed" {
                            active_tasks = active_tasks.saturating_add(1);
                        }
                    }
                }
                _ => {}
            }
        }
        turn.copy_text = copy_text.join("\n\n");
        turn.active_subagents = active_subagents;
        turn.active_tasks = active_tasks;
        turn.activity = if turn.running {
            turn.blocks
                .last()
                .map(ChatTurnProjection::activity_for_block)
                .unwrap_or(ChatActivityKind::Thinking)
        } else {
            ChatActivityKind::None
        };

        let parents = ToolParents::new(&turn.blocks);
        turn.step_count = 0;
        for (index, block) in turn.blocks.iter().enumerate() {
            if !matches!(block, ChatBlock::Text(_)) && parents.roots[index].is_none() {
                turn.step_count = turn.step_count.saturating_add(1);
            }
        }
        let latest_tool = if turn.running {
            turn.blocks
                .iter()
                .enumerate()
                .rev()
                .find(|(index, block)| {
                    matches!(block, ChatBlock::ToolUse { .. }) && parents.roots[*index].is_none()
                })
                .map(|(index, _)| index)
        } else {
            None
        };
        let block_count = turn.blocks.len();
        let mut rows = Vec::new();
        for (index, block) in turn.blocks.iter().enumerate() {
            if parents.roots[index].is_some() {
                continue;
            }
            let Some(row) = ChatTurnProjection::project_row(
                turn,
                index,
                block,
                block_count,
                latest_tool,
                &parents.children[index],
            ) else {
                continue;
            };
            let ChatTurnRow::Tool(call) = row else {
                rows.push(row);
                continue;
            };
            if call.live {
                rows.push(ChatTurnRow::Tool(call));
                continue;
            }
            match rows.last_mut() {
                Some(ChatTurnRow::FinishedTools { calls, .. }) => calls.push(call),
                _ => rows.push(ChatTurnRow::FinishedTools {
                    index: call.index,
                    calls: vec![call],
                }),
            }
        }
        turn.rows = rows;
    }

    pub(super) fn activity_counts(items: &[ChatItem]) -> (u32, u32) {
        let mut subagents = 0u32;
        let mut tasks = 0u32;
        for item in items {
            let ChatItem::Turn(turn) = item else {
                continue;
            };
            subagents = subagents.saturating_add(turn.active_subagents);
            tasks = tasks.saturating_add(turn.active_tasks);
        }
        (subagents, tasks)
    }

    fn project_row(
        turn: &ChatTurn,
        index: usize,
        block: &ChatBlock,
        block_count: usize,
        latest_tool: Option<usize>,
        children: &[usize],
    ) -> Option<ChatTurnRow> {
        let index = u32::try_from(index).unwrap_or(u32::MAX);
        match block {
            ChatBlock::Text(text) => Some(ChatTurnRow::Text {
                index,
                text: text.clone(),
            }),
            ChatBlock::Thinking(text) => Some(ChatTurnRow::Thinking {
                index,
                text: text.clone(),
                latest: index as usize + 1 == block_count,
            }),
            ChatBlock::ToolUse {
                name, args, kind, ..
            } => Some(ChatTurnRow::Tool(ChatTurnProjection::project_tool(
                turn,
                index,
                name,
                args,
                *kind,
                latest_tool == Some(index as usize),
                children,
            ))),
            ChatBlock::Subagent(subagent) => Some(ChatTurnRow::Subagent(
                ChatTurnProjection::project_subagent(turn, index, subagent, children),
            )),
            ChatBlock::Diff {
                path,
                old_text,
                new_text,
                ..
            } => Some(ChatTurnRow::Diff(ChatTurnProjection::project_diff(
                index,
                path,
                old_text.as_deref().unwrap_or_default(),
                new_text,
            ))),
            ChatBlock::Plan { steps } => Some(ChatTurnRow::Plan {
                index,
                steps: steps
                    .iter()
                    .map(|step| ChatPlanItem {
                        content: step.content.clone(),
                        status: ChatTurnProjection::plan_status(&step.status),
                    })
                    .collect(),
            }),
            ChatBlock::ToolResult {
                content, is_error, ..
            } => Some(ChatTurnRow::ToolResult {
                index,
                content: content.clone(),
                is_error: *is_error,
            }),
            ChatBlock::Reconnect { attempt, total } => Some(ChatTurnRow::Reconnect {
                index,
                attempt: *attempt,
                total: *total,
            }),
        }
    }

    fn activity_for_block(block: &ChatBlock) -> ChatActivityKind {
        match block {
            ChatBlock::Text(_) => ChatActivityKind::Writing,
            ChatBlock::Thinking(_) => ChatActivityKind::Thinking,
            ChatBlock::ToolUse {
                name, args, kind, ..
            } => kind
                .and_then(|kind| Self::classified_activity(kind, name))
                .unwrap_or_else(|| Self::activity_for_tool(name, args)),
            ChatBlock::Subagent(_) => ChatActivityKind::Subagent,
            ChatBlock::Diff { path, .. } => {
                if let Some(path) = LanguageIconPath::from_hint(path) {
                    ChatActivityKind::Language(path)
                } else {
                    ChatActivityKind::Diff
                }
            }
            ChatBlock::Plan { .. } => ChatActivityKind::Plan,
            ChatBlock::ToolResult { is_error: true, .. } => ChatActivityKind::Error,
            ChatBlock::ToolResult { .. } => ChatActivityKind::Output,
            ChatBlock::Reconnect { .. } => ChatActivityKind::Reconnect,
        }
    }
}

struct ToolParents {
    roots: Vec<Option<usize>>,
    children: Vec<Vec<usize>>,
}

impl ToolParents {
    fn new(blocks: &[ChatBlock]) -> Self {
        let mut calls = HashMap::new();
        for (index, block) in blocks.iter().enumerate() {
            let call_id = match block {
                ChatBlock::ToolUse { call_id, .. } => Some(call_id.as_str()),
                ChatBlock::Subagent(subagent) => Some(subagent.call_id.as_str()),
                _ => None,
            };
            if let Some(call_id) = call_id {
                calls.entry(call_id).or_insert(index);
            }
        }
        let mut direct = Vec::with_capacity(blocks.len());
        let mut adjacent = None;
        for (index, block) in blocks.iter().enumerate() {
            let guardian = matches!(block, ChatBlock::ToolUse { name, .. } if ChatTurnProjection::is_guardian(name));
            let parent = match block {
                ChatBlock::ToolUse {
                    parent_call_id: Some(parent),
                    ..
                } => calls.get(parent.as_str()).copied(),
                ChatBlock::Subagent(subagent) => subagent
                    .parent_call_id
                    .as_deref()
                    .and_then(|parent| calls.get(parent).copied()),
                ChatBlock::ToolUse { .. } if guardian => adjacent,
                ChatBlock::ToolResult { call_id, .. } if !call_id.is_empty() => {
                    calls.get(call_id.as_str()).copied()
                }
                _ => None,
            }
            .filter(|&parent| parent != index);
            direct.push(parent);
            match block {
                ChatBlock::ToolUse { .. } if guardian => {}
                ChatBlock::ToolUse { .. } | ChatBlock::Subagent(_) => adjacent = Some(index),
                _ => adjacent = None,
            }
        }
        let mut roots = vec![None; blocks.len()];
        let mut children = vec![Vec::new(); blocks.len()];
        for index in 0..blocks.len() {
            let Some(mut parent) = direct[index] else {
                continue;
            };
            let mut seen = vec![false; blocks.len()];
            seen[index] = true;
            let mut cyclic = false;
            while let Some(next) = direct[parent] {
                if seen[next] {
                    cyclic = true;
                    break;
                }
                seen[parent] = true;
                parent = next;
            }
            if cyclic {
                continue;
            }
            roots[index] = Some(parent);
            children[parent].push(index);
        }
        Self { roots, children }
    }
}

#[cfg(test)]
mod tests;
