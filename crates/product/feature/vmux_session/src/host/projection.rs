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
            };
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
            for _ in 0..blocks.len() {
                let Some(next) = direct[parent] else {
                    break;
                };
                if next == parent {
                    break;
                }
                parent = next;
            }
            roots[index] = Some(parent);
            children[parent].push(index);
        }
        Self { roots, children }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vmux_api::chat::{
        ChatDiffLineKind, ChatSubagent, ChatToolArgumentValue, ChatToolArguments, ChatToolChild,
        ChatToolKind,
    };

    #[test]
    fn guardian_authorization_uses_its_own_activity_instead_of_general_thinking() {
        for (name, protocol, kind, activity) in [
            (
                "Guardian Review",
                vmux_api::session::ToolKind::Think,
                ChatToolKind::Guardian,
                ChatActivityKind::Guardian,
            ),
            (
                "Consider the next step",
                vmux_api::session::ToolKind::Think,
                ChatToolKind::Other,
                ChatActivityKind::Thinking,
            ),
            (
                "guardian_read_policy",
                vmux_api::session::ToolKind::Read,
                ChatToolKind::ReadFile,
                ChatActivityKind::ReadFile,
            ),
        ] {
            let mut turn = ChatTurn {
                running: true,
                blocks: vec![ChatBlock::ToolUse {
                    call_id: "call".into(),
                    name: name.into(),
                    args: "{}".into(),
                    parent_call_id: None,
                    kind: Some(protocol),
                }],
                ..Default::default()
            };
            ChatTurnProjection::apply(&mut turn);
            let ChatTurnRow::Tool(call) = &turn.rows[0] else {
                panic!("tool row");
            };
            assert_eq!(call.kind, kind);
            assert_eq!(call.activity, activity);
        }
    }

    #[test]
    fn typed_tool_kind_takes_precedence_over_an_agent_specific_title() {
        let mut turn = ChatTurn {
            running: true,
            blocks: vec![ChatBlock::ToolUse {
                call_id: "call".into(),
                name: "execute command".into(),
                args: "{}".into(),
                parent_call_id: None,
                kind: Some(vmux_api::session::ToolKind::Read),
            }],
            ..Default::default()
        };
        ChatTurnProjection::apply(&mut turn);
        let ChatTurnRow::Tool(call) = &turn.rows[0] else {
            panic!("tool row");
        };
        assert_eq!(call.kind, ChatToolKind::ReadFile);
        assert_eq!(call.activity, ChatActivityKind::ReadFile);
    }

    #[test]
    fn claude_and_vibe_tool_names_share_command_read_and_search_classification() {
        for name in ["Bash", "run_command", "exec_command"] {
            assert_eq!(
                ChatTurnProjection::tool_kind(name, r#"{"command":"rg foo src"}"#),
                ChatToolKind::Command
            );
        }
        for name in ["Read", "read_file", "Read src/main.rs"] {
            assert_eq!(
                ChatTurnProjection::tool_kind(name, r#"{"file_path":"src/main.rs"}"#),
                ChatToolKind::ReadFile
            );
        }
        for name in ["Glob", "Grep", "list_directory"] {
            assert_eq!(
                ChatTurnProjection::tool_kind(name, "{}"),
                ChatToolKind::Search
            );
        }
    }

    #[test]
    fn projects_nested_tools_typed_arguments_and_finished_groups() {
        let mut turn = ChatTurn {
            blocks: vec![
                ChatBlock::ToolUse {
                    call_id: "read".into(),
                    name: "read_file".into(),
                    args: r#"{"arguments":{"path":"/tmp/SKILL.md","limit":3},"server":"vmux"}"#
                        .into(),
                    parent_call_id: None,

                    kind: None,
                },
                ChatBlock::ToolResult {
                    call_id: "read".into(),
                    content: "done".into(),
                    is_error: false,
                },
                ChatBlock::ToolUse {
                    call_id: "run".into(),
                    name: "run".into(),
                    args: r#"{"command":"cargo test"}"#.into(),
                    parent_call_id: None,

                    kind: None,
                },
            ],
            ..Default::default()
        };

        ChatTurnProjection::apply(&mut turn);

        let ChatTurnRow::FinishedTools { calls, .. } = &turn.rows[0] else {
            panic!("expected folded tools");
        };
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].kind, ChatToolKind::ReadSkill);
        assert_eq!(calls[0].file_path.as_deref(), Some("/tmp/SKILL.md"));
        assert_eq!(calls[0].children.len(), 1);
        assert!(matches!(
            &calls[0].arguments,
            ChatToolArguments::Fields(fields)
                if fields
                    .iter()
                    .any(|field| matches!(field.value, ChatToolArgumentValue::Path(_)))
        ));
        assert!(matches!(
            &calls[1].arguments,
            ChatToolArguments::Fields(fields)
                if fields
                    .iter()
                    .any(|field| matches!(field.value, ChatToolArgumentValue::Code(_)))
        ));
    }

    #[test]
    fn live_tool_stays_expanded_and_diff_lines_are_precomputed() {
        let mut turn = ChatTurn {
            blocks: vec![
                ChatBlock::ToolUse {
                    call_id: "run".into(),
                    name: "python".into(),
                    args: r#"{"script":"print(1)"}"#.into(),
                    parent_call_id: None,

                    kind: None,
                },
                ChatBlock::Diff {
                    call_id: "diff".into(),
                    path: "src/main.py".into(),
                    old_text: Some("old\n".into()),
                    new_text: "new\n".into(),
                },
            ],
            running: true,
            ..Default::default()
        };

        ChatTurnProjection::apply(&mut turn);

        assert_eq!(
            turn.activity,
            ChatActivityKind::Language("language.py".into())
        );
        let ChatTurnRow::Tool(call) = &turn.rows[0] else {
            panic!("expected live tool");
        };
        assert!(call.live);
        let ChatTurnRow::Diff(diff) = &turn.rows[1] else {
            panic!("expected diff");
        };
        assert_eq!(diff.name, "main.py");
        assert_eq!(diff.lines.len(), 2);
        assert_eq!(diff.lines[0].kind, ChatDiffLineKind::Removed);
        assert_eq!(diff.lines[1].kind, ChatDiffLineKind::Added);
    }

    #[test]
    fn malformed_arguments_remain_visible() {
        assert_eq!(
            ChatTurnProjection::tool_arguments("not json"),
            ChatToolArguments::Raw("not json".into())
        );
    }

    #[test]
    fn hierarchy_is_owned_by_host_projection() {
        let mut turn = ChatTurn {
            blocks: vec![
                ChatBlock::ToolUse {
                    call_id: "read".into(),
                    name: "read_file".into(),
                    args: "{}".into(),
                    parent_call_id: None,

                    kind: None,
                },
                ChatBlock::ToolUse {
                    call_id: "review".into(),
                    name: "guardian_review".into(),
                    args: "{}".into(),
                    parent_call_id: None,

                    kind: None,
                },
                ChatBlock::ToolResult {
                    call_id: "review".into(),
                    content: "done".into(),
                    is_error: false,
                },
                ChatBlock::ToolResult {
                    call_id: String::new(),
                    content: "standalone".into(),
                    is_error: false,
                },
                ChatBlock::ToolUse {
                    call_id: "run".into(),
                    name: "run".into(),
                    args: "{}".into(),
                    parent_call_id: None,

                    kind: None,
                },
            ],
            running: true,
            ..Default::default()
        };

        ChatTurnProjection::apply(&mut turn);
        let ChatTurnRow::FinishedTools { calls, .. } = &turn.rows[0] else {
            panic!("expected read tool");
        };
        let read = &calls[0];
        assert_eq!(read.children.len(), 2);
        assert!(matches!(&read.children[0], ChatToolChild::Tool(call) if call.index == 1));
        assert!(matches!(
            &read.children[1],
            ChatToolChild::Result { index: 2, .. }
        ));
        assert!(!read.live);
        assert_eq!(turn.step_count, 3);
        assert!(matches!(
            &turn.rows[1],
            ChatTurnRow::ToolResult { index: 3, .. }
        ));
        assert!(matches!(&turn.rows[2], ChatTurnRow::Tool(call) if call.index == 4 && call.live));
    }

    #[test]
    fn activity_counts_use_projected_turn_state() {
        let mut turn = ChatTurn {
            blocks: vec![
                ChatBlock::Subagent(Box::new(ChatSubagent {
                    call_id: "agent".into(),
                    provider: "codex".into(),
                    title: "worker".into(),
                    status: "in_progress".into(),
                    activity: String::new(),
                    agent_name: None,
                    thread_id: None,
                    parent_thread_id: None,
                    child_thread_ids: Vec::new(),
                    parent_call_id: None,
                    prompt: None,
                    model: None,
                    reasoning_effort: None,
                    raw_input: String::new(),
                })),
                ChatBlock::Plan {
                    steps: vec![
                        vmux_api::chat::ChatPlanStep {
                            content: "done".into(),
                            status: "completed".into(),
                        },
                        vmux_api::chat::ChatPlanStep {
                            content: "next".into(),
                            status: "pending".into(),
                        },
                    ],
                },
            ],
            ..Default::default()
        };
        ChatTurnProjection::apply(&mut turn);

        assert_eq!(
            ChatTurnProjection::activity_counts(&[ChatItem::Turn(turn)]),
            (1, 1)
        );
    }
}
