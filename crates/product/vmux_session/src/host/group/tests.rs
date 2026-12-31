use super::*;
use vmux_api::chat::{ChatToolChild, ChatTurnRow};
use vmux_api::protocol::AgentPromptComposition;

#[test]
fn inter_agent_requests_remain_agent_activity_without_creating_user_prompts() {
    let content = "<codex_delegation><source_thread_id>peer</source_thread_id><input>Review the next PR</input></codex_delegation>";
    let messages = vec![
        Message::from("My actual request"),
        Message::ToolResult {
            call_id: "fco_peer".into(),
            content: content.into(),
            is_error: false,
        },
        ChatMessages::assistant(vec![AssistantBlock::Text("Reviewing it".into())]),
    ];
    let ids = vec![
        vmux_api::session::EventId::new("human"),
        vmux_api::session::EventId::new("peer"),
        vmux_api::session::EventId::new("response"),
    ];
    let items = ChatMessages::new(&[], &messages, &[], &[], false)
        .with_event_ids(&ids)
        .all();
    assert_eq!(items.len(), 2);
    assert!(
        matches!(&items[0], ChatItem::User { text, event_id, .. } if text == "My actual request" && event_id == "human")
    );
    let ChatItem::Turn(turn) = &items[1] else {
        panic!("peer requests belong to agent activity");
    };
    assert!(
        matches!(&turn.blocks[0], ChatBlock::ToolResult { content: actual, .. } if actual == content)
    );
    assert_eq!(turn.block_ids[0], "peer");
    let only_agents = ChatMessages::new(&[], &messages[1..], &[], &[], false).all();
    assert!(
        only_agents
            .iter()
            .all(|item| matches!(item, ChatItem::Turn(_)))
    );
}

#[test]
fn splits_steps_and_answer_folds_tool_result() {
    let msgs = vec![
        Message::from("hi"),
        ChatMessages::assistant(vec![
            AssistantBlock::Thinking("t".into()),
            ChatMessages::tool("c1"),
        ]),
        Message::ToolResult {
            call_id: "c1".into(),
            content: "ok".into(),
            is_error: false,
        },
        ChatMessages::assistant(vec![AssistantBlock::Text("done".into())]),
    ];
    let items = ChatMessages::new(&[], &msgs, &[], &[], false).all();
    assert_eq!(items.len(), 2);
    assert!(matches!(&items[0], ChatItem::User { text, .. } if text == "hi"));
    let ChatItem::Turn(t) = &items[1] else {
        panic!()
    };
    assert_eq!(t.step_count, 2);
    assert_eq!(t.blocks.len(), 4);
    assert!(matches!(t.blocks[2], ChatBlock::ToolResult { .. }));
    assert!(matches!(&t.blocks[3], ChatBlock::Text(text) if text == "done"));
    assert!(!t.running);
}

#[test]
fn user_attachments_are_projected_into_chat_items() {
    let messages = vec![Message::from((
        "inspect",
        vec![AgentAttachment {
            path: "/tmp/image.png".into(),
            name: "image.png".into(),
            mime_type: "image/png".into(),
            size: 3,
        }],
    ))];

    let items = ChatMessages::new(&[], &messages, &[], &[], false).all();

    assert!(matches!(
        &items[0],
        ChatItem::User {
            text, attachments, ..
        }
            if text == "inspect"
                && attachments.len() == 1
                && attachments[0].path == "/tmp/image.png"
    ));
}

#[test]
fn one_turn_per_user_durations_by_ordinal() {
    let msgs = vec![
        Message::from("a"),
        ChatMessages::assistant(vec![AssistantBlock::Text("1".into())]),
        Message::from("b"),
        ChatMessages::assistant(vec![AssistantBlock::Text("2".into())]),
    ];
    let items = ChatMessages::new(&[], &msgs, &[], &[5, 9], false).all();
    assert_eq!(items.len(), 4);
    let ChatItem::Turn(t0) = &items[1] else {
        panic!()
    };
    let ChatItem::Turn(t1) = &items[3] else {
        panic!()
    };
    assert_eq!(t0.duration_secs, Some(5));
    assert_eq!(t1.duration_secs, Some(9));
}

#[test]
fn recent_window_retains_the_prompt_for_its_leading_assistant_turn() {
    let messages = vec![
        Message::from("a"),
        ChatMessages::assistant(vec![AssistantBlock::Text("one".into())]),
        Message::from("b"),
        ChatMessages::assistant(vec![AssistantBlock::Text("two".into())]),
        Message::from("c"),
        ChatMessages::assistant(vec![AssistantBlock::Text("three".into())]),
    ];
    let page = ChatMessages::new(&[], &messages, &[], &[], false).tail_with_prompt(3);
    assert_eq!((page.start, page.end, page.total), (2, 6, 6));
    assert!(matches!(&page.items[0], ChatItem::User { text, .. } if text == "b"));
    assert!(matches!(&page.items[1], ChatItem::Turn(turn) if turn.copy_text == "two"));
    let page = ChatMessages::new(&[], &messages, &[], &[], false).tail_with_prompt(2);
    assert_eq!((page.start, page.end, page.total), (4, 6, 6));
    assert!(matches!(&page.items[0], ChatItem::User { text, .. } if text == "c"));
}

#[test]
fn tail_page_only_clones_recent_items() {
    let messages = vec![
        Message::from("a"),
        ChatMessages::assistant(vec![AssistantBlock::Text("one".into())]),
        Message::from("b"),
        ChatMessages::assistant(vec![AssistantBlock::Text("two".into())]),
        Message::from("c"),
        ChatMessages::assistant(vec![AssistantBlock::Text("three".into())]),
    ];

    let messages = ChatMessages::new(&[], &messages, &[], &[1, 2, 3], false);
    let page = TranscriptPage::from(ChatPageTail {
        messages: &messages,
        limit: 3,
    });

    assert_eq!((page.start, page.end, page.total), (3, 6, 6));
    assert_eq!(page.items.len(), 3);
    assert!(matches!(&page.items[0], ChatItem::Turn(turn) if turn.duration_secs == Some(2)));
    assert!(matches!(&page.items[1], ChatItem::User { text, .. } if text == "c"));
}

#[test]
fn grouped_items_keep_their_message_timestamps() {
    let messages = vec![
        Message::from("question"),
        ChatMessages::assistant(vec![AssistantBlock::Text("answer".into())]),
    ];

    let items = ChatMessages::new(&[], &messages, &[10, 20], &[], false)
        .between(0, usize::MAX)
        .items;

    assert!(matches!(
        &items[0],
        ChatItem::User {
            created_at_ms: 10,
            ..
        }
    ));
    assert!(matches!(
        &items[1],
        ChatItem::Turn(ChatTurn {
            created_at_ms: 20,
            ..
        })
    ));
}

#[test]
fn a_turn_keeps_its_first_agent_event_timestamp() {
    let messages = vec![
        Message::from("question"),
        ChatMessages::assistant(vec![AssistantBlock::Thinking("thinking".into())]),
        Message::ToolResult {
            call_id: "call-1".into(),
            content: "output".into(),
            is_error: false,
        },
        ChatMessages::assistant(vec![AssistantBlock::Text("answer".into())]),
    ];

    let items = ChatMessages::new(&[], &messages, &[10, 20, 30, 40], &[], false)
        .between(0, usize::MAX)
        .items;

    assert!(matches!(
        &items[1],
        ChatItem::Turn(ChatTurn {
            created_at_ms: 20,
            ..
        })
    ));
}

#[test]
fn older_page_ends_at_requested_cursor() {
    let messages = vec![
        Message::from("a"),
        ChatMessages::assistant(vec![AssistantBlock::Text("one".into())]),
        Message::from("b"),
        ChatMessages::assistant(vec![AssistantBlock::Text("two".into())]),
    ];

    let page = ChatMessages::new(&[], &messages, &[], &[1, 2], false).before(3, 2);

    assert_eq!((page.start, page.end, page.total), (1, 3, 4));
    assert!(matches!(&page.items[0], ChatItem::Turn(turn) if turn.duration_secs == Some(1)));
    assert!(matches!(&page.items[1], ChatItem::User { text, .. } if text == "b"));
}

#[test]
fn private_continuation_starts_hidden_turn() {
    let private = String::from(AgentPromptComposition(
        "",
        Some("Project selected. Continue the original request."),
    ));
    let messages = vec![
        Message::from("fix it"),
        ChatMessages::assistant(vec![AssistantBlock::Text("Choose a project.".into())]),
        Message::from(private),
        ChatMessages::assistant(vec![AssistantBlock::Text("Which branch?".into())]),
    ];

    let items = ChatMessages::new(&[], &messages, &[], &[], false).all();

    assert_eq!(items.len(), 3);
    assert!(matches!(&items[0], ChatItem::User { text, .. } if text == "fix it"));
    assert!(matches!(
        &items[1],
        ChatItem::Turn(turn)
            if matches!(&turn.blocks[0], ChatBlock::Text(text) if text == "Choose a project.")
    ));
    assert!(matches!(
        &items[2],
        ChatItem::Turn(turn)
            if matches!(&turn.blocks[0], ChatBlock::Text(text) if text == "Which branch?")
    ));
}

#[test]
fn private_context_is_collapsed_separately_from_display_prompt() {
    let private = String::from(AgentPromptComposition(
        "show me something fun",
        Some("project policy"),
    ));
    let messages = vec![Message::from(format!("show me something fun{private}"))];

    let items = ChatMessages::new(&[], &messages, &[], &[], false).all();

    assert!(matches!(
        &items[0],
        ChatItem::User { text, context, .. }
            if text == "show me something fun"
                && context.as_deref() == Some("project policy")
    ));
}

#[test]
fn missing_duration_is_none() {
    let msgs = vec![
        Message::from("a"),
        ChatMessages::assistant(vec![AssistantBlock::Text("1".into())]),
        Message::from("b"),
        ChatMessages::assistant(vec![AssistantBlock::Text("2".into())]),
    ];
    let items = ChatMessages::new(&[], &msgs, &[], &[5], false).all();
    let ChatItem::Turn(t1) = &items[3] else {
        panic!()
    };
    assert_eq!(t1.duration_secs, None);
}

#[test]
fn running_marks_and_nulls_last_turn() {
    let msgs = vec![
        Message::from("a"),
        ChatMessages::assistant(vec![AssistantBlock::Text("1".into())]),
    ];
    let items = ChatMessages::new(&[], &msgs, &[], &[5], true).all();
    let ChatItem::Turn(t) = &items[1] else {
        panic!()
    };
    assert!(t.running);
    assert_eq!(t.duration_secs, None);
}

#[test]
fn running_emits_empty_tail_turn_after_user() {
    let msgs = vec![Message::from("a")];
    let items = ChatMessages::new(&[], &msgs, &[], &[], true).all();
    assert_eq!(items.len(), 2);
    let ChatItem::Turn(t) = &items[1] else {
        panic!()
    };
    assert!(t.running);
    assert_eq!(t.step_count, 0);
    assert!(t.blocks.is_empty());
}

#[test]
fn preserves_step_and_prose_order() {
    let msgs = vec![
        Message::from("a"),
        ChatMessages::assistant(vec![
            AssistantBlock::Text("before".into()),
            ChatMessages::tool("c1"),
            AssistantBlock::Text("after".into()),
        ]),
    ];
    let items = ChatMessages::new(&[], &msgs, &[], &[], false).all();
    let ChatItem::Turn(turn) = &items[1] else {
        panic!()
    };
    assert!(matches!(&turn.blocks[0], ChatBlock::Text(text) if text == "before"));
    assert!(matches!(&turn.blocks[1], ChatBlock::ToolUse { .. }));
    assert!(matches!(&turn.blocks[2], ChatBlock::Text(text) if text == "after"));
}

#[test]
fn unmatched_tool_result_remains_a_step() {
    let msgs = vec![
        Message::from("a"),
        Message::ToolResult {
            call_id: "missing".into(),
            content: "output".into(),
            is_error: false,
        },
    ];
    let items = ChatMessages::new(&[], &msgs, &[], &[], false).all();
    let ChatItem::Turn(turn) = &items[1] else {
        panic!()
    };
    assert_eq!(turn.step_count, 1);
}

#[test]
fn guardian_and_results_count_as_one_tool_step() {
    let msgs = vec![
        Message::from("a"),
        ChatMessages::assistant(vec![
            AssistantBlock::ToolUse {
                call_id: "read-1".into(),
                name: "read_file".into(),
                args: "{}".into(),
                parent_call_id: None,

                kind: None,
            },
            AssistantBlock::ToolUse {
                call_id: "review-1".into(),
                name: "guardian_review".into(),
                args: "{}".into(),
                parent_call_id: None,

                kind: None,
            },
        ]),
        Message::ToolResult {
            call_id: "read-1".into(),
            content: "output".into(),
            is_error: false,
        },
    ];
    let items = ChatMessages::new(&[], &msgs, &[], &[], false).all();
    let ChatItem::Turn(turn) = &items[1] else {
        panic!()
    };
    assert_eq!(turn.step_count, 1);
}

#[test]
fn subagent_children_and_results_fold_into_one_visible_step() {
    let msgs = vec![
        Message::from("a"),
        ChatMessages::assistant(vec![
            ChatMessages::subagent("agent-1"),
            AssistantBlock::ToolUse {
                call_id: "read-1".into(),
                name: "read_file".into(),
                args: "{}".into(),
                parent_call_id: Some("agent-1".into()),

                kind: None,
            },
        ]),
        Message::ToolResult {
            call_id: "read-1".into(),
            content: "file contents".into(),
            is_error: false,
        },
        Message::ToolResult {
            call_id: "agent-1".into(),
            content: "done".into(),
            is_error: false,
        },
    ];

    let items = ChatMessages::new(&[], &msgs, &[], &[], false).all();
    let ChatItem::Turn(turn) = &items[1] else {
        panic!()
    };
    assert_eq!(turn.step_count, 1);
    assert!(matches!(&turn.blocks[0], ChatBlock::Subagent(_)));
    let [ChatTurnRow::Subagent(subagent)] = turn.rows.as_slice() else {
        panic!("expected one visible subagent");
    };
    assert!(
        matches!(subagent.children.as_slice(), [ChatToolChild::Tool(call), ChatToolChild::Result { index: 2, content, .. }, ChatToolChild::Result { index: 3, .. }] if call.index == 1 && content == "file contents")
    );
}

#[test]
fn collapses_consecutive_reconnect_updates() {
    let msgs = vec![
        Message::from("a"),
        ChatMessages::assistant(vec![AssistantBlock::Text(
            "Reconnecting... 1/5\n\nReconnecting… 2/5\nReconnecting 3/5".into(),
        )]),
    ];
    let items = ChatMessages::new(&[], &msgs, &[], &[], true).all();
    let ChatItem::Turn(turn) = &items[1] else {
        panic!()
    };
    assert_eq!(turn.blocks.len(), 1);
    assert!(matches!(
        turn.blocks[0],
        ChatBlock::Reconnect {
            attempt: 3,
            total: 5
        }
    ));
    assert_eq!(turn.step_count, 1);
}

#[test]
fn reconnect_updates_do_not_swallow_prose() {
    let msgs = vec![
        Message::from("a"),
        ChatMessages::assistant(vec![AssistantBlock::Text(
            "before\nReconnecting... 2/5\nafter".into(),
        )]),
    ];
    let items = ChatMessages::new(&[], &msgs, &[], &[], false).all();
    let ChatItem::Turn(turn) = &items[1] else {
        panic!()
    };
    assert!(matches!(&turn.blocks[0], ChatBlock::Text(text) if text == "before"));
    assert!(matches!(
        turn.blocks[1],
        ChatBlock::Reconnect {
            attempt: 2,
            total: 5
        }
    ));
    assert!(matches!(&turn.blocks[2], ChatBlock::Text(text) if text == "after"));
}
