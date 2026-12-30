use super::*;
use vmux_api::chat::{
    ChatDiffLineKind, ChatPlanStep, ChatSubagent, ChatToolArgumentValue, ChatToolArguments,
    ChatToolChild, ChatToolKind,
};
use vmux_api::session::ToolKind;

#[test]
fn guardian_authorization_uses_its_own_activity_instead_of_general_thinking() {
    for (name, protocol, kind, activity) in [
        (
            "Guardian Review",
            ToolKind::Think,
            ChatToolKind::Guardian,
            ChatActivityKind::Guardian,
        ),
        (
            "Consider the next step",
            ToolKind::Think,
            ChatToolKind::Other,
            ChatActivityKind::Thinking,
        ),
        (
            "guardian_read_policy",
            ToolKind::Read,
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
        let () = ChatTurnProjection(&mut turn).into();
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
            kind: Some(ToolKind::Read),
        }],
        ..Default::default()
    };
    let () = ChatTurnProjection(&mut turn).into();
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
            ChatToolKind::from(ToolDescriptor {
                name,
                args: r#"{"command":"rg foo src"}"#,
            }),
            ChatToolKind::Command
        );
    }
    for name in ["Read", "read_file", "Read src/main.rs"] {
        assert_eq!(
            ChatToolKind::from(ToolDescriptor {
                name,
                args: r#"{"file_path":"src/main.rs"}"#,
            }),
            ChatToolKind::ReadFile
        );
    }
    for name in ["Glob", "Grep", "list_directory"] {
        assert_eq!(
            ChatToolKind::from(ToolDescriptor { name, args: "{}" }),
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
                args: r#"{"arguments":{"path":"/tmp/SKILL.md","limit":3},"server":"vmux"}"#.into(),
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

    let () = ChatTurnProjection(&mut turn).into();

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

    let () = ChatTurnProjection(&mut turn).into();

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
        ChatToolArguments::from(arguments::RawToolArguments("not json")),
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

    let () = ChatTurnProjection(&mut turn).into();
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
                    ChatPlanStep {
                        content: "done".into(),
                        status: "completed".into(),
                    },
                    ChatPlanStep {
                        content: "next".into(),
                        status: "pending".into(),
                    },
                ],
            },
        ],
        ..Default::default()
    };
    let () = ChatTurnProjection(&mut turn).into();

    assert_eq!(
        <(u32, u32)>::from(ChatActivityCounts(&[ChatItem::Turn(turn)])),
        (1, 1)
    );
}

#[test]
fn self_parented_and_cyclic_tool_blocks_remain_visible() {
    let mut turn = ChatTurn {
        running: true,
        blocks: vec![
            ChatBlock::ToolUse {
                call_id: "self".into(),
                parent_call_id: Some("self".into()),
                name: "bash".into(),
                args: "{}".into(),
                kind: None,
            },
            ChatBlock::ToolUse {
                call_id: "a".into(),
                parent_call_id: Some("b".into()),
                name: "bash".into(),
                args: "{}".into(),
                kind: None,
            },
            ChatBlock::ToolUse {
                call_id: "b".into(),
                parent_call_id: Some("a".into()),
                name: "bash".into(),
                args: "{}".into(),
                kind: None,
            },
        ],
        ..Default::default()
    };
    let () = ChatTurnProjection(&mut turn).into();
    let projected_indices: Vec<u32> = turn
        .rows
        .iter()
        .flat_map(|row| match row {
            ChatTurnRow::Tool(call) => vec![call.index],
            ChatTurnRow::FinishedTools { calls, .. } => {
                calls.iter().map(|call| call.index).collect()
            }
            _ => Vec::new(),
        })
        .collect();
    assert_eq!(projected_indices, vec![0, 1, 2]);
    assert_eq!(turn.step_count, 3);
}
