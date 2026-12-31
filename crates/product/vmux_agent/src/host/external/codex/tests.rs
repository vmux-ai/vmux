use std::collections::HashMap;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;

use rusqlite::Connection;
use vmux_contract::session::{ArchiveState, ProviderSession};

use super::*;
use crate::host::external::Timestamp;
use crate::host::external::conversation::FileConversation;

#[test]
fn bounded_initial_tail_backfills_every_message_through_the_first_prompt() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.jsonl");
    let mut body = String::new();
    let mut expected = Vec::new();
    for index in 0..1230 {
        let (role, text) = if index == 0 {
            ("user", "First request".to_string())
        } else {
            ("assistant", format!("Answer {index}"))
        };
        let content_kind = if role == "user" {
            "input_text"
        } else {
            "output_text"
        };
        body.push_str(&serde_json::json!({"type":"response_item", "payload":{"type":"message", "role":role, "content":[{"type":content_kind, "text":text}]}}).to_string());
        body.push('\n');
        expected.push(if index == 0 {
            Message::from(text)
        } else {
            Message::Assistant {
                blocks: vec![AssistantBlock::Text(text)],
            }
        });
    }
    fs::write(&path, body).unwrap();
    let tail = Reader::conversation_file(&path, None, None, FileConversation::TAIL_BYTES).unwrap();
    assert_eq!(tail.history.entries.len(), 512);
    let mut actual = tail.messages();
    let mut before = tail.history.file.as_ref().and_then(|file| file.before);
    let mut pages = 0;
    while let Some(boundary) = before {
        let page = Reader::before(&path, boundary, None).unwrap();
        assert!(
            page.history
                .file
                .as_ref()
                .and_then(|file| file.before)
                .is_none_or(|next| next < boundary)
        );
        let mut prefix = page
            .history
            .entries
            .into_iter()
            .map(|(_, message)| message)
            .collect::<Vec<_>>();
        prefix.append(&mut actual);
        actual = prefix;
        before = page.history.file.as_ref().and_then(|file| file.before);
        pages += 1;
    }
    assert_eq!(pages, 2);
    assert_eq!(actual, expected);
}

#[test]
fn oversized_middle_record_does_not_hide_an_older_prompt() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("history.jsonl");
    let mut body = serde_json::json!({"type":"response_item", "payload":{"type":"message", "role":"user", "content":[{"type":"input_text", "text":"First request"}]}}).to_string();
    body.push('\n');
    body.push_str(&"x".repeat((FileConversation::TAIL_BYTES + 1024) as usize));
    body.push('\n');
    body.push_str(&serde_json::json!({"type":"response_item", "payload":{"type":"message", "role":"assistant", "content":[{"type":"output_text", "text":"Latest answer"}]}}).to_string());
    body.push('\n');
    fs::write(&path, body).unwrap();
    let tail = Reader::conversation_file(&path, None, None, FileConversation::TAIL_BYTES).unwrap();
    let mut before = tail.history.file.as_ref().and_then(|file| file.before);
    let mut found = Vec::new();
    while let Some(boundary) = before {
        let page = Reader::before(&path, boundary, None).unwrap();
        assert!(
            page.history
                .file
                .as_ref()
                .and_then(|file| file.before)
                .is_none_or(|next| next < boundary)
        );
        found.extend(page.history.entries.into_iter().map(|(_, message)| message));
        before = page.history.file.as_ref().and_then(|file| file.before);
    }
    assert_eq!(found, vec![Message::from("First request")]);
}
struct Fixture {
    root: tempfile::TempDir,
}

impl Fixture {
    fn new() -> Self {
        Self {
            root: tempfile::tempdir().unwrap(),
        }
    }

    fn path(&self) -> &Path {
        self.root.path()
    }

    fn write(&self, path: &str, content: &str) {
        let path = self.path().join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, content).unwrap();
    }

    fn archive(&self, id: &str, archived: bool, archived_at: Option<i64>, updated_at: i64) {
        let connection = Connection::open(self.path().join("state_5.sqlite")).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS threads (id TEXT PRIMARY KEY, archived INTEGER NOT NULL, archived_at INTEGER, updated_at INTEGER NOT NULL)",
            )
            .unwrap();
        connection
            .execute(
                "INSERT OR REPLACE INTO threads (id, archived, archived_at, updated_at) VALUES (?1, ?2, ?3, ?4)",
                rusqlite::params![id, archived, archived_at, updated_at],
            )
            .unwrap();
    }
}

#[test]
fn accepted_file_identity_preserves_append_cursor_and_restarts_replacement_reads() {
    let fixture = tempfile::tempdir().unwrap();
    let path = fixture.path().join("history.jsonl");
    let original = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"original"}]}}
"#;
    fs::write(&path, original).unwrap();
    let initial = Reader::conversation_file(&path, None, None, 4096).unwrap();
    let known = initial.history.file.as_ref().unwrap();
    let appended = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"appended"}]}}
"#;
    fs::write(&path, format!("{original}{appended}")).unwrap();
    let updated =
        Reader::conversation_file(&path, Some(initial.cursor), Some(known), 4096).unwrap();
    assert_eq!(updated.messages(), [Message::from("appended")]);
    let replacement = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"replacement beginning"}]}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"replacement ending"}]}}
"#;
    let temporary = fixture.path().join("replacement.jsonl");
    fs::write(&temporary, replacement).unwrap();
    fs::rename(&temporary, &path).unwrap();
    let replaced = Reader::conversation_file(
        &path,
        Some(updated.cursor),
        updated.history.file.as_ref(),
        4096,
    )
    .unwrap();
    assert_eq!(
        replaced.messages(),
        [
            Message::from("replacement beginning"),
            Message::from("replacement ending")
        ]
    );
    fs::write(&path, appended).unwrap();
    let truncated = Reader::conversation_file(
        &path,
        Some(replaced.cursor),
        replaced.history.file.as_ref(),
        4096,
    )
    .unwrap();
    assert_eq!(truncated.messages(), [Message::from("appended")]);
}

#[test]
fn codex_reader_joins_the_index_to_rollout_metadata() {
    let fixture = Fixture::new();
    fixture.write(
        "session_index.jsonl",
        r#"{"id":"01a14fcc-f46a-7c12-b000-779be98d72ae","thread_name":"Casual greeting","updated_at":"2026-10-18T16:16:54.778882Z"}
"#,
    );
    fixture.write(
        "sessions/2026/10/18/rollout-2026-10-18T18-16-34-01a14fcc-f46a-7c12-b000-779be98d72ae.jsonl",
        r#"{"type":"session_meta","payload":{"session_id":"01a14fcc-f46a-7c12-b000-779be98d72ae","timestamp":"2026-10-18T16:16:34.454Z","cwd":"/work/vmux"}}
"#,
    );

    let sessions = Vec::<ProviderSession>::try_from(&Reader::at(fixture.path())).unwrap();

    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].sid, "01a14fcc-f46a-7c12-b000-779be98d72ae");
    assert_eq!(sessions[0].cwd, "/work/vmux");
    assert_eq!(sessions[0].name, "Casual greeting");
}

#[test]
fn codex_reader_projects_the_native_archive_state() {
    let fixture = Fixture::new();
    let sid = "01a14fcc-f46a-7c12-b000-779be98d72ae";
    fixture.write(
        "session_index.jsonl",
        &format!(
            "{{\"id\":\"{sid}\",\"thread_name\":\"Archived task\",\"updated_at\":\"2026-10-18T16:16:54Z\"}}\n"
        ),
    );
    fixture.write(
        &format!("sessions/2026/10/18/rollout-2026-10-18T18-16-34-{sid}.jsonl"),
        &format!(
            "{{\"type\":\"session_meta\",\"payload\":{{\"session_id\":\"{sid}\",\"timestamp\":\"2026-10-18T16:16:34Z\",\"cwd\":\"/work/vmux\"}}}}\n"
        ),
    );
    fixture.archive(sid, true, Some(1_760_806_000), 1_760_806_000);

    let archived = Vec::<ProviderSession>::try_from(&Reader::at(fixture.path())).unwrap();

    assert_eq!(
        archived[0].archive,
        Some(ArchiveState::Archived(1_760_806_000_000))
    );

    fixture.archive(sid, false, None, 1_760_806_100);
    let active = Vec::<ProviderSession>::try_from(&Reader::from((
        fixture.path(),
        archived
            .iter()
            .map(|entry| (entry.sid.clone(), entry.created_at))
            .collect(),
    )))
    .unwrap();

    assert_eq!(
        active[0].archive,
        Some(ArchiveState::Active(1_760_806_100_000))
    );
}

#[test]
fn codex_writer_updates_the_native_archive_state() {
    let fixture = Fixture::new();
    let sid = "01a14fcc-f46a-7c12-b000-779be98d72ae";
    fixture.archive(sid, false, None, 1_760_806_000);
    let reader = Reader::at(fixture.path());

    let archived = ArchiveState::try_from(super::CodexArchiveWriteJob {
        root: fixture.path().to_path_buf(),
        sid: sid.to_string(),
        archived: true,
    })
    .unwrap();
    let states = Option::<HashMap<String, ArchiveState>>::try_from(&reader)
        .unwrap()
        .unwrap();

    assert!(matches!(archived, ArchiveState::Archived(_)));
    assert_eq!(states.get(sid), Some(&archived));

    let active = ArchiveState::try_from(super::CodexArchiveWriteJob {
        root: fixture.path().to_path_buf(),
        sid: sid.to_string(),
        archived: false,
    })
    .unwrap();
    let states = Option::<HashMap<String, ArchiveState>>::try_from(&reader)
        .unwrap()
        .unwrap();

    assert!(matches!(active, ArchiveState::Active(_)));
    assert_eq!(states.get(sid), Some(&active));
}

#[test]
fn codex_reader_loads_visible_conversation_without_starting_the_agent() {
    let fixture = Fixture::new();
    let sid = "01a14fcc-f46a-7c12-b000-779be98d72ae";
    fixture.write(
        "sessions/2026/10/18/rollout-2026-10-18T18-16-34-01a14fcc-f46a-7c12-b000-779be98d72ae.jsonl",
        r#"{"type":"session_meta","payload":{"session_id":"01a14fcc-f46a-7c12-b000-779be98d72ae","timestamp":"2026-10-18T16:16:34.454Z","cwd":"/work/vmux"}}
{"type":"response_item","payload":{"type":"message","role":"developer","content":[{"type":"input_text","text":"hidden"}]}}
{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"Fix session loading"}]}}
{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"Done"}]}}
{"type":"custom_tool_call_output","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"hidden"}]}}
"#,
    );

    let messages = Reader::at(fixture.path())
        .conversation(
            sid,
            i64::from(Timestamp("2026-10-18T16:16:34.454Z")),
            None,
            None,
        )
        .unwrap()
        .messages();

    assert_eq!(
        messages,
        vec![
            Message::from("Fix session loading"),
            Message::Assistant {
                blocks: vec![AssistantBlock::Text("Done".into())],
            },
        ]
    );
}

#[test]
fn codex_reader_restores_native_tool_activity() {
    let lines = [
        r#"{"type":"response_item","payload":{"type":"custom_tool_call","id":"ctc_1","call_id":"call_exec","name":"exec","input":"const result = await tools.exec_command({\"cmd\":\"git status\"});"}}"#,
        r#"{"type":"response_item","payload":{"type":"custom_tool_call_output","id":"ctco_1","call_id":"call_exec","output":[{"type":"input_text","text":"Script completed\n"},{"type":"input_text","text":"clean"}]}}"#,
        r#"{"type":"response_item","payload":{"type":"function_call","id":"fc_1","call_id":"call_wait","name":"wait","arguments":"{\"cell_id\":\"98\"}"}}"#,
        r#"{"type":"response_item","payload":{"type":"function_call_output","id":"fco_1","call_id":"call_wait","output":"finished"}}"#,
        r#"{"type":"response_item","payload":{"type":"web_search_call","id":"ws_1","status":"completed","action":{"type":"search","query":"vmux"}}}"#,
        r#"{"type":"response_item","payload":{"type":"reasoning","id":"rs_1","summary":[{"type":"summary_text","text":"Inspecting the workspace"}]}}"#,
    ];
    let messages = lines
        .into_iter()
        .filter_map(|line| {
            let fallback_id = String::from(ConversationIdentity(line));
            serde_json::from_str::<CodexConversationLine>(line)
                .unwrap()
                .message(fallback_id)
        })
        .collect::<Vec<_>>();

    let search_arguments = match &messages[4] {
        Message::Assistant { blocks } => match &blocks[0] {
            AssistantBlock::ToolUse { args, .. } => args.clone(),
            _ => panic!("search tool"),
        },
        _ => panic!("search message"),
    };
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&search_arguments).unwrap(),
        serde_json::json!({"type":"search", "query":"vmux"})
    );

    assert_eq!(
        messages,
        vec![
            Message::Assistant {
                blocks: vec![AssistantBlock::ToolUse {
                    call_id: "call_exec".into(),
                    name: "exec".into(),
                    args: r#"const result = await tools.exec_command({"cmd":"git status"});"#
                        .into(),
                    parent_call_id: None,

                    kind: None,
                }],
            },
            Message::ToolResult {
                call_id: "call_exec".into(),
                content: "Script completed\n\nclean".into(),
                is_error: false,
            },
            Message::Assistant {
                blocks: vec![AssistantBlock::ToolUse {
                    call_id: "call_wait".into(),
                    name: "wait".into(),
                    args: r#"{"cell_id":"98"}"#.into(),
                    parent_call_id: None,

                    kind: None,
                }],
            },
            Message::ToolResult {
                call_id: "call_wait".into(),
                content: "finished".into(),
                is_error: false,
            },
            Message::Assistant {
                blocks: vec![AssistantBlock::ToolUse {
                    call_id: "ws_1".into(),
                    name: "web_search".into(),
                    args: search_arguments,
                    parent_call_id: None,

                    kind: None,
                }],
            },
            Message::Assistant {
                blocks: vec![AssistantBlock::Thinking("Inspecting the workspace".into())],
            },
        ]
    );
}

#[test]
fn codex_reader_restores_web_search_without_a_provider_id() {
    let messages = Vec::<Message>::from(CodexLine(
        r#"{"type":"response_item","payload":{"type":"web_search_call","status":"completed","action":{"type":"search","query":"vmux"}}}"#,
    ));

    let Message::Assistant { blocks } = &messages[0] else {
        panic!()
    };
    let AssistantBlock::ToolUse {
        call_id,
        name,
        args,
        ..
    } = &blocks[0]
    else {
        panic!()
    };
    assert!(call_id.starts_with("codex-history-"));
    assert_eq!(name, "web_search");
    assert!(args.contains("vmux"));
}

#[test]
fn codex_reader_ignores_internal_user_envelopes() {
    let lines = [
        r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<subagent_notification>hidden</subagent_notification>"}],"internal_chat_message_metadata_passthrough":{"content_item_kinds":["multi_agent.subagent_notification"]}}}"#,
        r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"<codex_internal_context source=\"goal\">hidden</codex_internal_context>"}]}}"#,
    ];

    for line in lines {
        let fallback_id = String::from(ConversationIdentity(line));
        let line = serde_json::from_str::<CodexConversationLine>(line).unwrap();
        assert!(line.message(fallback_id).is_none());
    }
}

#[test]
fn codex_reader_restores_image_attachments() {
    let fixture = Fixture::new();
    let image = fixture.path().join("screenshot.png");
    fs::write(&image, [1, 2, 3]).unwrap();
    let line = serde_json::json!({
        "type": "response_item",
        "payload": {
            "type": "message",
            "role": "user",
            "content": [
                {"type": "input_text", "text": format!("<image name=[Image #1] path=\"{}\">", image.display())},
                {"type": "input_image", "image_url": "data:image/png;base64,AQID"},
                {"type": "input_text", "text": "</image>"},
                {"type": "input_text", "text": "Review this [Image #1]"}
            ],
            "internal_chat_message_metadata_passthrough": {
                "content_item_kinds": ["user.text", "user.image", "user.text", "user.text"]
            }
        }
    });
    let line = serde_json::from_value::<CodexConversationLine>(line).unwrap();

    let Some(Message::User { text, attachments }) = line.message("fallback".into()) else {
        panic!()
    };

    assert_eq!(text, "Review this [Image #1]");
    assert_eq!(attachments.len(), 1);
    assert_eq!(attachments[0].path, image.to_string_lossy());
    assert_eq!(attachments[0].name, "screenshot.png");
    assert_eq!(attachments[0].mime_type, "image/png");
    assert_eq!(attachments[0].size, 3);
}

#[test]
fn codex_conversation_reads_only_the_bounded_file_tail() {
    let fixture = Fixture::new();
    let path = "sessions/rollout.jsonl";
    fixture.write(
        path,
        &format!(
            "{}\n{}\n{}\n",
            "x".repeat(256),
            r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"old"}]}}"#,
            r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"latest"}]}}"#,
        ),
    );

    let read = Reader::conversation_file(&fixture.path().join(path), None, None, 180).unwrap();

    assert!(read.history.tail);
    let source = fs::read_to_string(fixture.path().join(path)).unwrap();
    let latest_offset = source.rfind(r#"{"type":"response_item""#).unwrap() as u64;
    assert_eq!(
        read.history.file.as_ref().unwrap().positions,
        [(latest_offset, 0)]
    );
    assert_eq!(
        read.messages(),
        vec![Message::Assistant {
            blocks: vec![AssistantBlock::Text("latest".into())],
        }]
    );
}

#[test]
fn codex_conversation_resumes_after_the_last_complete_record() {
    let fixture = Fixture::new();
    let path = fixture.path().join("sessions/rollout.jsonl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let first = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"first"}]}}"#;
    let second = r#"{"type":"response_item","payload":{"type":"message","role":"assistant","content":[{"type":"output_text","text":"second"}]}}"#;
    let half = second.floor_char_boundary(second.len() / 2);
    fs::write(&path, format!("{first}\n{}", second.get(..half).unwrap())).unwrap();

    let initial = Reader::conversation_file(&path, None, None, 1024).unwrap();

    assert_eq!(initial.messages(), vec![Message::from("first")]);
    assert_eq!(initial.cursor, first.len() as u64 + 1);
    fs::write(&path, format!("{first}\n{second}\n")).unwrap();

    let appended = Reader::conversation_file(&path, Some(initial.cursor), None, 1024).unwrap();

    assert!(!appended.history.tail);
    assert_eq!(
        appended.messages(),
        vec![Message::Assistant {
            blocks: vec![AssistantBlock::Text("second".into())],
        }]
    );
    assert_eq!(appended.cursor, fs::metadata(path).unwrap().len());
}

#[test]
fn codex_conversation_batches_incremental_records_without_skipping_them() {
    let fixture = Fixture::new();
    let path = fixture.path().join("sessions/rollout.jsonl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let initial = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"initial"}]}}"#;
    fs::write(&path, format!("{initial}\n")).unwrap();
    let initial = Reader::conversation_file(&path, None, None, 1024).unwrap();
    let mut content = fs::read_to_string(&path).unwrap();
    for index in 0..513 {
        content.push_str(&format!(
            "{{\"type\":\"response_item\",\"payload\":{{\"type\":\"message\",\"role\":\"user\",\"content\":[{{\"type\":\"input_text\",\"text\":\"{index}\"}}]}}}}\n"
        ));
    }
    fs::write(&path, content).unwrap();

    let first = Reader::conversation_file(&path, Some(initial.cursor), None, 1024).unwrap();
    let second = Reader::conversation_file(&path, Some(first.cursor), None, 1024).unwrap();

    assert_eq!(first.messages().len(), FileConversation::TAIL_MESSAGES);
    assert!(!first.complete);
    assert_eq!(second.messages(), vec![Message::from("512")]);
    assert!(second.complete);
    assert_eq!(second.cursor, fs::metadata(path).unwrap().len());
}

#[test]
fn codex_file_facts_report_real_offsets_after_invalid_records_and_keep_append_identity() {
    let fixture = Fixture::new();
    let path = fixture.path().join("sessions/facts.jsonl");
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let first = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"first"}]}}"#;
    let second = r#"{"type":"response_item","payload":{"type":"message","role":"user","content":[{"type":"input_text","text":"second"}]}}"#;
    let mut bytes = vec![b'x'; super::super::PROVIDER_LINE_LIMIT];
    bytes.extend_from_slice(b"\n\xff\n");
    let first_offset = bytes.len() as u64;
    bytes.extend_from_slice(first.as_bytes());
    bytes.push(b'\n');
    let second_offset = bytes.len() as u64;
    bytes.extend_from_slice(second.as_bytes());
    bytes.push(b'\n');
    fs::write(&path, &bytes).unwrap();
    let initial = Reader::conversation_file(&path, Some(0), None, 1024).unwrap();
    assert_eq!(
        initial.messages(),
        [Message::from("first"), Message::from("second")]
    );
    let facts = initial.history.file.as_ref().unwrap();
    assert_eq!(facts.positions, [(first_offset, 0), (second_offset, 0)]);
    assert_eq!(facts.cursor, bytes.len() as u64);
    let identity = facts.identity.clone();
    let next_offset = bytes.len() as u64;
    bytes.extend_from_slice(second.as_bytes());
    bytes.push(b'\n');
    fs::write(&path, &bytes).unwrap();
    let next = Reader::conversation_file(&path, Some(initial.cursor), None, 1024).unwrap();
    let facts = next.history.file.as_ref().unwrap();
    assert_eq!(facts.identity, identity);
    assert_eq!(facts.positions, [(next_offset, 0)]);
    assert_eq!(next.messages(), [Message::from("second")]);
    assert_eq!(facts.cursor, bytes.len() as u64);
}

#[test]
fn codex_reader_uses_rollout_activity_after_the_index_timestamp() {
    let fixture = Fixture::new();
    fixture.write(
        "session_index.jsonl",
        r#"{"id":"01a14fcc-f46a-7c12-b000-779be98d72ae","thread_name":"Resumed task","updated_at":"1970-01-01T00:00:01Z"}
"#,
    );
    fixture.write(
        "sessions/2026/10/02/rollout-2026-10-02T12-44-37-01a14fcc-f46a-7c12-b000-779be98d72ae.jsonl",
        r#"{"type":"session_meta","payload":{"session_id":"01a14fcc-f46a-7c12-b000-779be98d72ae","timestamp":"2026-10-02T10:44:37.930Z","cwd":"/work/vmux"}}
"#,
    );

    let sessions = Vec::<ProviderSession>::try_from(&Reader::at(fixture.path())).unwrap();

    assert_eq!(sessions.len(), 1);
    assert!(sessions[0].updated_at > i64::from(Timestamp("1970-01-01T00:00:01Z")));
}

#[test]
fn codex_reader_uses_lookup_hints_when_rollout_still_exists() {
    let fixture = Fixture::new();
    fixture.write(
        "session_index.jsonl",
        r#"{"id":"01a14fcc-f46a-7c12-b000-779be98d72ae","thread_name":"Updated title","updated_at":"2026-10-21T03:00:00Z"}
"#,
    );
    fixture.write(
        "sessions/2026/10/21/rollout-2026-10-21T02-59-50-01a14fcc-f46a-7c12-b000-779be98d72ae.jsonl",
        "not read while cached\n",
    );
    let previous = ProviderSession {
        sid: "01a14fcc-f46a-7c12-b000-779be98d72ae".into(),
        cwd: "/work/vmux".into(),
        created_at: i64::from(Timestamp("2026-10-21T02:59:50Z")),
        ..Default::default()
    };

    let sessions = Vec::<ProviderSession>::try_from(&Reader::from((
        fixture.path(),
        vec![(previous.sid, previous.created_at)],
    )))
    .unwrap();

    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].name, "Updated title");
}

#[test]
fn codex_reader_drops_cached_metadata_after_rollout_removal() {
    let fixture = Fixture::new();
    fixture.write(
        "session_index.jsonl",
        r#"{"id":"01a14fcc-f46a-7c12-b000-779be98d72ae","thread_name":"Removed","updated_at":"2026-10-21T03:00:00Z"}
"#,
    );
    let previous = ProviderSession {
        sid: "01a14fcc-f46a-7c12-b000-779be98d72ae".into(),
        cwd: "/work/vmux".into(),
        created_at: i64::from(Timestamp("2026-10-21T02:59:50Z")),
        ..Default::default()
    };

    let sessions = Vec::<ProviderSession>::try_from(&Reader::from((
        fixture.path(),
        vec![(previous.sid, previous.created_at)],
    )))
    .unwrap();

    assert!(sessions.is_empty());
}

#[cfg(unix)]
#[test]
fn codex_reader_rejects_a_symlinked_cached_rollout_directory() {
    let fixture = Fixture::new();
    fixture.write(
        "session_index.jsonl",
        r#"{"id":"01a14fcc-f46a-7c12-b000-779be98d72ae","thread_name":"Task","updated_at":"2026-10-21T03:00:00Z"}
"#,
    );
    let target = fixture.path().join("rollouts");
    fs::create_dir_all(&target).unwrap();
    let date_parent = fixture.path().join("sessions/2026/10");
    fs::create_dir_all(&date_parent).unwrap();
    symlink(target, date_parent.join("21")).unwrap();
    let previous = ProviderSession {
        sid: "01a14fcc-f46a-7c12-b000-779be98d72ae".into(),
        cwd: "/work/vmux".into(),
        created_at: i64::from(Timestamp("2026-10-21T02:59:50Z")),
        ..Default::default()
    };

    let result = Vec::<ProviderSession>::try_from(&Reader::from((
        fixture.path(),
        vec![(previous.sid, previous.created_at)],
    )));

    assert!(result.is_err());
}

#[test]
fn codex_reader_rejects_filename_identity_spoofing() {
    let fixture = Fixture::new();
    fixture.write(
        "session_index.jsonl",
        r#"{"id":"01a14fcc-f46a-7c12-b000-779be98d72ae","thread_name":"Task","updated_at":"2026-10-21T03:00:00Z"}
"#,
    );
    fixture.write(
        "sessions/rollout-01a14fcc-f46a-7c12-b000-779be98d72ae.jsonl",
        r#"{"type":"session_meta","payload":{"session_id":"01a14fcc-f46a-7c12-b000-000000000000","timestamp":"2026-10-21T02:00:00Z","cwd":"/spoofed"}}
"#,
    );

    let sessions = Vec::<ProviderSession>::try_from(&Reader::at(fixture.path())).unwrap();

    assert!(sessions.is_empty());
}
