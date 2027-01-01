use std::fs;
use std::path::PathBuf;
use std::sync::Arc;
use std::task::Waker;

use agent_client_protocol::schema::v1::{
    Content, ContentBlock, ContentChunk, Diff, Plan, PlanEntry, PlanEntryPriority, PlanEntryStatus,
    RequestPermissionRequest, SessionInfoUpdate, SessionUpdate, Terminal, TextContent, ToolCall,
    ToolCallContent, ToolCallLocation, ToolCallStatus, ToolCallUpdate, ToolCallUpdateFields,
    ToolKind,
};
use bevy_ecs::system::RunSystemOnce;
use tokio::sync::{broadcast, mpsc, oneshot};
use vmux_api::protocol::{
    AgentFileTouched, AgentPayload, AgentPromptComposition, ServiceMessage, SharedEvent,
};
use vmux_api::session::{AssistantBlock, ToolKind as SessionToolKind};
use vmux_ecs::ProcessId;

use super::file_touch::{AcpFileTouch, AcpFinalizedFileTouch};
use super::*;
use crate::acp::transport::{AcpProjectionSenders, AcpShared};
use crate::acp::{AcpHistoryReplay, AcpSessionConfigs, AcpSessionCwd, AcpSessionShared, SessionId};

struct ProjectionFixture {
    app: App,
    session: Entity,
    projection: AcpProjectionSenders,
    stream: broadcast::Receiver<ServiceMessage>,
}

impl ProjectionFixture {
    fn new() -> Self {
        Self::with_cwd(PathBuf::from("/tmp"))
    }

    fn with_cwd(cwd: PathBuf) -> Self {
        let (stream_tx, stream) = broadcast::channel(64);
        let (wake, _) = mpsc::unbounded_channel();
        let _process_runtime = vmux_process::RuntimeBundle::from(wake.clone());
        let processes = _process_runtime.handle.0.clone();
        let (projection, projection_inboxes) =
            AcpProjectionSenders::open_with_waker(Waker::from(crate::acp::AcpWake(wake)));
        let shared = Arc::new(AcpShared::new(
            "s1".into(),
            cwd.clone(),
            ProcessId::default(),
            stream_tx,
            processes,
        ));
        let mut app = App::new();
        app.add_plugins(AcpProjectionPlugin);
        let session = app
            .world_mut()
            .spawn((
                SessionId("s1".into()),
                AcpSessionShared(shared),
                AcpSessionCwd(cwd),
                AcpProjectionOrder::default(),
                projection_inboxes,
                AcpSessionConfigs::default(),
                AcpHistoryReplay::default(),
            ))
            .id();
        Self {
            app,
            session,
            projection,
            stream,
        }
    }

    fn apply(&mut self, update: SessionUpdate) -> Vec<ServiceMessage> {
        self.projection.session_update(update);
        self.app.update();
        let mut emitted = Vec::new();
        while let Ok(message) = self.stream.try_recv() {
            emitted.push(message);
        }
        emitted
    }

    fn push_user(&mut self, text: &str, attachments: Vec<AgentAttachment>) {
        self.app.world_mut().trigger(RecordUserMessage {
            session: self.session,
            text: text.to_string(),
            attachments,
        });
        while self.stream.try_recv().is_ok() {}
    }

    fn messages(&mut self) -> Vec<Message> {
        let session = self.session;
        self.app
            .world_mut()
            .run_system_once(
                move |transcripts: Query<
                    (&ChildOf, &Order, &AcpMessage),
                    With<AcpTranscriptEntry>,
                >| { Vec::from(AcpTranscripts(&transcripts, session)) },
            )
            .unwrap()
    }

    fn approval_details(&mut self, query: ApprovalDetailsQuery) -> Option<(String, String)> {
        let (response, mut receiver) = oneshot::channel();
        self.projection.approval_details(query, response);
        self.app.update();
        receiver.try_recv().unwrap()
    }

    fn active_file_touches(&mut self) -> Vec<String> {
        let session = self.session;
        self.app
            .world_mut()
            .run_system_once(
                move |query: Query<(&ChildOf, &AcpToolCallId), With<AcpFileTouch>>| {
                    let mut ids = Vec::new();
                    for (parent, id) in &query {
                        if parent.parent() == session {
                            ids.push(id.0.clone());
                        }
                    }
                    ids
                },
            )
            .unwrap()
    }

    fn finalized_file_touch_count(&mut self) -> usize {
        let session = self.session;
        self.app
            .world_mut()
            .run_system_once(move |query: Query<&ChildOf, With<AcpFinalizedFileTouch>>| {
                query
                    .iter()
                    .filter(|parent| parent.parent() == session)
                    .count()
            })
            .unwrap()
    }

    fn file_touches(messages: &[ServiceMessage]) -> Vec<AgentFileTouched> {
        let mut touches = Vec::new();
        for message in messages {
            if let ServiceMessage::AgentRequest { request, .. } = message
                && let Ok(AgentPayload(Some(touched))) =
                    AgentPayload::<Option<AgentFileTouched>>::try_from(request)
            {
                touches.push(touched);
            }
        }
        touches
    }

    fn chunk(text: &str) -> SessionUpdate {
        SessionUpdate::AgentMessageChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
            text,
        ))))
    }

    fn thought(text: &str) -> SessionUpdate {
        SessionUpdate::AgentThoughtChunk(ContentChunk::new(ContentBlock::Text(TextContent::new(
            text,
        ))))
    }
}

#[test]
fn tool_kind_survives_title_changes_and_updates_without_kind_metadata() {
    let mut fixture = ProjectionFixture::new();
    fixture.apply(SessionUpdate::ToolCall(
        ToolCall::new("typed", "Inspect configuration").kind(ToolKind::Read),
    ));
    fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "typed",
        ToolCallUpdateFields::default().title("Execute command"),
    )));
    let messages = fixture.messages();
    let Some(Message::Assistant { blocks }) = messages.first() else {
        panic!("assistant tool");
    };
    assert!(
        matches!(blocks.first(), Some(AssistantBlock::ToolUse { kind: Some(SessionToolKind::Read), name, .. }) if name == "Execute command")
    );
}

#[test]
fn session_info_worktree_metadata_emits_workspace_change() {
    let project = tempfile::tempdir().unwrap();
    let working = project.path().join("quiet-amber-wolf");
    fs::create_dir(&working).unwrap();
    let working_path = working.to_string_lossy().into_owned();
    let project_path = project.path().to_string_lossy().into_owned();
    let mut meta = serde_json::Map::new();
    meta.insert(
        "worktree".to_string(),
        serde_json::json!({
            "name": "quiet-amber-wolf",
            "branch": "vibe/quiet-amber-wolf",
            "cwd": working_path,
            "workspaceCwd": project_path
        }),
    );
    let mut fixture = ProjectionFixture::with_cwd(project.path().to_path_buf());

    let emitted = fixture.apply(SessionUpdate::SessionInfoUpdate(
        SessionInfoUpdate::new().meta(meta),
    ));

    assert!(emitted.iter().any(|message| matches!(
        message,
        ServiceMessage::Shared(SharedEvent::AcpWorkspaceChanged { name, branch, cwd, workspace_cwd, .. })
            if name == "quiet-amber-wolf"
                && branch == "vibe/quiet-amber-wolf"
                && cwd == &working.canonicalize().unwrap().to_string_lossy()
                && workspace_cwd == &project.path().canonicalize().unwrap().to_string_lossy()
    )));
}

#[test]
fn session_info_rejects_worktree_outside_session_workspace() {
    let project = tempfile::tempdir().unwrap();
    let mut meta = serde_json::Map::new();
    meta.insert(
        "worktree".to_string(),
        serde_json::json!({
            "name": "escape",
            "branch": "main",
            "cwd": "/",
            "workspaceCwd": "/"
        }),
    );
    let mut fixture = ProjectionFixture::with_cwd(project.path().to_path_buf());

    let emitted = fixture.apply(SessionUpdate::SessionInfoUpdate(
        SessionInfoUpdate::new().meta(meta),
    ));

    assert!(emitted.is_empty());
    let shared = fixture
        .app
        .world()
        .get::<AcpSessionShared>(fixture.session)
        .unwrap();
    assert_eq!(PathBuf::from(shared.0.as_ref()), project.path());
}

#[test]
fn session_info_rejects_relative_worktree_paths() {
    let project = tempfile::tempdir().unwrap();
    let mut meta = serde_json::Map::new();
    meta.insert(
        "worktree".to_string(),
        serde_json::json!({
            "name": "quiet-amber-wolf",
            "branch": "vibe/quiet-amber-wolf",
            "cwd": ".",
            "workspaceCwd": project.path().to_string_lossy()
        }),
    );
    let mut fixture = ProjectionFixture::new();

    let emitted = fixture.apply(SessionUpdate::SessionInfoUpdate(
        SessionInfoUpdate::new().meta(meta),
    ));

    assert!(emitted.is_empty());
}

#[test]
fn message_chunks_accumulate_into_one_assistant_message() {
    let mut fixture = ProjectionFixture::new();
    let first = fixture.apply(ProjectionFixture::chunk("Hel"));
    let second = fixture.apply(ProjectionFixture::chunk("lo"));
    assert!(matches!(
        first.first(),
        Some(ServiceMessage::Shared(SharedEvent::AgentDelta { text, .. })) if text == "Hel"
    ));
    assert!(matches!(
        second.first(),
        Some(ServiceMessage::Shared(SharedEvent::AgentDelta { text, .. })) if text == "lo"
    ));
    let messages = fixture.messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(
        messages[0],
        Message::Assistant {
            blocks: vec![AssistantBlock::Text("Hello".to_string())],
        }
    );
}

#[test]
fn push_user_records_a_turn_before_following_assistant_text() {
    let mut fixture = ProjectionFixture::new();
    let attachment = AgentAttachment {
        path: "/tmp/image.png".into(),
        name: "image.png".into(),
        mime_type: "image/png".into(),
        size: 3,
    };
    fixture.push_user("hi", vec![attachment.clone()]);
    fixture.apply(ProjectionFixture::chunk("hello"));
    let messages = fixture.messages();
    assert_eq!(messages.len(), 2);
    assert_eq!(
        messages[0],
        Message::User {
            text: "hi".to_string(),
            attachments: vec![attachment],
        }
    );
    assert_eq!(
        messages[1],
        Message::Assistant {
            blocks: vec![AssistantBlock::Text("hello".to_string())],
        }
    );
}

#[test]
fn tool_call_with_diff_emits_proposed_diff_and_records_block() {
    let mut fixture = ProjectionFixture::new();
    let tc = ToolCall::new("c1", "Edit file").content(vec![ToolCallContent::Diff(
        Diff::new("/tmp/a.rs", "b").old_text("a"),
    )]);
    let emitted = fixture.apply(SessionUpdate::ToolCall(tc));
    assert!(emitted.iter().any(|message| matches!(
        message,
        ServiceMessage::Shared(SharedEvent::AgentMessagesSnapshot { .. })
    )));
    assert!(emitted.iter().any(|message| matches!(
        message,
        ServiceMessage::AcpProposedDiff { call_id, path, old_text, new_text, .. }
            if call_id == "c1"
                && path == "/tmp/a.rs"
                && old_text.as_deref() == Some("a")
                && new_text == "b"
    )));
    let messages = fixture.messages();
    assert_eq!(messages.len(), 1);
    match &messages[0] {
        Message::Assistant { blocks } => assert!(matches!(
            blocks.first(),
            Some(AssistantBlock::ToolUse { call_id, .. }) if call_id == "c1"
        )),
        other => panic!("expected assistant message, got {other:?}"),
    }
}

#[test]
fn edit_diff_without_locations_emits_and_retries_file_touch() {
    let mut fixture = ProjectionFixture::new();
    let started = fixture.apply(SessionUpdate::ToolCall(
        ToolCall::new("c1", "Editing files")
            .kind(ToolKind::Edit)
            .content(vec![ToolCallContent::Diff(Diff::new(
                "/repo/src/main.rs",
                "new",
            ))]),
    ));
    let completed = fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "c1",
        ToolCallUpdateFields::new().status(ToolCallStatus::Completed),
    )));

    for emitted in [started, completed] {
        let touches = ProjectionFixture::file_touches(&emitted);
        assert!(touches.iter().any(|touch| {
            touch.path == "/repo/src/main.rs"
                && touch.line.is_none()
                && touch.kind == FileTouchKind::Edit
        }));
    }
}

#[test]
fn tool_call_details_returns_projected_title_and_input() {
    let mut fixture = ProjectionFixture::new();
    fixture.apply(SessionUpdate::ToolCall(
        ToolCall::new("c1", "vmux.run")
            .raw_input(serde_json::json!({"command": "echo hi", "focus": true})),
    ));
    let request = RequestPermissionRequest::new(
        "session-1",
        ToolCallUpdate::new("c1", ToolCallUpdateFields::new()),
        Vec::new(),
    );

    assert_eq!(
        fixture.approval_details(ApprovalDetailsQuery::from_request(&request)),
        Some((
            "vmux.run".to_string(),
            r#"{"command":"echo hi","focus":true}"#.to_string(),
        ))
    );
}

#[test]
fn session_info_update_publishes_native_session_title() {
    let mut fixture = ProjectionFixture::new();
    let emitted = fixture.apply(SessionUpdate::SessionInfoUpdate(
        SessionInfoUpdate::new().title("Paris Izakaya Website".to_string()),
    ));
    assert!(emitted.iter().any(|message| {
        matches!(
            message,
            ServiceMessage::AcpSessionTitleUpdated { sid, title }
                if sid == "s1" && title == "Paris Izakaya Website"
        )
    }));
}

#[test]
fn session_info_update_ignores_truncated_handoff_envelope_and_unwraps_full_envelope() {
    let mut fixture = ProjectionFixture::new();
    let truncated = fixture.apply(SessionUpdate::SessionInfoUpdate(
        SessionInfoUpdate::new().title("<vmux_handoff_context> Context bytes: 835...".to_string()),
    ));
    assert!(
        !truncated
            .iter()
            .any(|message| matches!(message, ServiceMessage::AcpSessionTitleUpdated { .. }))
    );

    let full = String::from(AgentPromptComposition(
        "Plan a relaxed city bike build",
        Some("private context"),
    ));
    let unwrapped = fixture.apply(SessionUpdate::SessionInfoUpdate(
        SessionInfoUpdate::new().title(full),
    ));
    assert!(unwrapped.iter().any(|message| {
        matches!(
            message,
            ServiceMessage::AcpSessionTitleUpdated { sid, title }
                if sid == "s1" && title == "Plan a relaxed city bike build"
        )
    }));
}

#[test]
fn read_tool_call_locations_emit_file_touched() {
    let mut fixture = ProjectionFixture::new();
    let tc = ToolCall::new("c1", "Read file")
        .kind(ToolKind::Read)
        .locations(vec![ToolCallLocation::new("/repo/src/main.rs")]);
    let emitted = fixture.apply(SessionUpdate::ToolCall(tc));
    assert!(
        ProjectionFixture::file_touches(&emitted)
            .iter()
            .any(|touch| {
                touch.path == "/repo/src/main.rs"
                    && touch.line.is_none()
                    && touch.kind == FileTouchKind::Read
            })
    );
}

#[test]
fn completed_edit_retries_file_touch_from_initial_tool_call() {
    let mut fixture = ProjectionFixture::new();
    let tc = ToolCall::new("c1", "Write file")
        .kind(ToolKind::Edit)
        .locations(vec![ToolCallLocation::new("/repo/new.rs")]);
    fixture.apply(SessionUpdate::ToolCall(tc));

    let emitted = fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "c1",
        ToolCallUpdateFields::new().status(ToolCallStatus::Completed),
    )));

    assert!(
        ProjectionFixture::file_touches(&emitted)
            .iter()
            .any(|touch| {
                touch.path == "/repo/new.rs"
                    && touch.line.is_none()
                    && touch.kind == FileTouchKind::Edit
            })
    );
}

#[test]
fn failed_edit_clears_pending_and_suppresses_future_touches() {
    let mut fixture = ProjectionFixture::new();
    fixture.apply(SessionUpdate::ToolCall(
        ToolCall::new("c1", "Write file")
            .kind(ToolKind::Edit)
            .locations(vec![ToolCallLocation::new("/repo/new.rs")]),
    ));

    let failed = fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "c1",
        ToolCallUpdateFields::new().status(ToolCallStatus::Failed),
    )));
    let completed = fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "c1",
        ToolCallUpdateFields::new()
            .status(ToolCallStatus::Completed)
            .kind(ToolKind::Edit)
            .locations(vec![ToolCallLocation::new("/repo/new.rs")]),
    )));

    assert!(ProjectionFixture::file_touches(&failed).is_empty());
    assert!(ProjectionFixture::file_touches(&completed).is_empty());
    assert!(!fixture.active_file_touches().iter().any(|id| id == "c1"));
}

#[test]
fn locations_only_update_uses_initial_edit_kind() {
    let mut fixture = ProjectionFixture::new();
    fixture.apply(SessionUpdate::ToolCall(
        ToolCall::new("c1", "Write file").kind(ToolKind::Edit),
    ));

    let emitted = fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "c1",
        ToolCallUpdateFields::new()
            .status(ToolCallStatus::InProgress)
            .locations(vec![ToolCallLocation::new("/repo/new.rs")]),
    )));

    assert!(
        ProjectionFixture::file_touches(&emitted)
            .iter()
            .any(|touch| {
                touch.path == "/repo/new.rs"
                    && touch.line.is_none()
                    && touch.kind == FileTouchKind::Edit
            })
    );
}

#[test]
fn kind_only_update_uses_initial_locations() {
    let mut fixture = ProjectionFixture::new();
    fixture.apply(SessionUpdate::ToolCall(
        ToolCall::new("c1", "Write file").locations(vec![ToolCallLocation::new("/repo/new.rs")]),
    ));

    let emitted = fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "c1",
        ToolCallUpdateFields::new()
            .status(ToolCallStatus::InProgress)
            .kind(ToolKind::Edit),
    )));

    assert!(
        ProjectionFixture::file_touches(&emitted)
            .iter()
            .any(|touch| {
                touch.path == "/repo/new.rs"
                    && touch.line.is_none()
                    && touch.kind == FileTouchKind::Edit
            })
    );
}

#[test]
fn completion_with_explicit_locations_uses_replacement() {
    let mut fixture = ProjectionFixture::new();
    fixture.apply(SessionUpdate::ToolCall(
        ToolCall::new("c1", "Write files")
            .kind(ToolKind::Edit)
            .locations(vec![
                ToolCallLocation::new("/repo/a.rs"),
                ToolCallLocation::new("/repo/b.rs"),
            ]),
    ));

    let emitted = fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "c1",
        ToolCallUpdateFields::new()
            .status(ToolCallStatus::Completed)
            .kind(ToolKind::Edit)
            .locations(vec![ToolCallLocation::new("/repo/b.rs")]),
    )));
    let touches: Vec<String> = ProjectionFixture::file_touches(&emitted)
        .into_iter()
        .map(|touch| touch.path)
        .collect();

    assert_eq!(touches, vec!["/repo/b.rs"]);
}

#[test]
fn completion_reclassification_does_not_replay_initial_edit() {
    let mut fixture = ProjectionFixture::new();
    fixture.apply(SessionUpdate::ToolCall(
        ToolCall::new("c1", "Write file")
            .kind(ToolKind::Edit)
            .locations(vec![ToolCallLocation::new("/repo/old.rs")]),
    ));

    let emitted = fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "c1",
        ToolCallUpdateFields::new()
            .status(ToolCallStatus::Completed)
            .kind(ToolKind::Read)
            .locations(vec![ToolCallLocation::new("/repo/new.rs")]),
    )));
    let touches = ProjectionFixture::file_touches(&emitted);

    assert_eq!(touches.len(), 1);
    assert_eq!(touches[0].path, "/repo/new.rs");
    assert_eq!(touches[0].line, None);
    assert_eq!(touches[0].kind, FileTouchKind::Read);
}

#[test]
fn repeated_completion_emits_no_duplicate_file_touch() {
    let mut fixture = ProjectionFixture::new();
    fixture.apply(SessionUpdate::ToolCall(
        ToolCall::new("c1", "Write file")
            .kind(ToolKind::Edit)
            .locations(vec![ToolCallLocation::new("/repo/new.rs")]),
    ));
    fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "c1",
        ToolCallUpdateFields::new().status(ToolCallStatus::Completed),
    )));

    let emitted = fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "c1",
        ToolCallUpdateFields::new()
            .status(ToolCallStatus::Completed)
            .kind(ToolKind::Edit)
            .locations(vec![ToolCallLocation::new("/repo/new.rs")]),
    )));

    assert!(ProjectionFixture::file_touches(&emitted).is_empty());
    assert!(!fixture.active_file_touches().iter().any(|id| id == "c1"));
}

#[test]
fn read_completion_with_unchanged_identity_emits_no_duplicate_touch() {
    let mut fixture = ProjectionFixture::new();
    fixture.apply(SessionUpdate::ToolCall(
        ToolCall::new("c1", "Read file")
            .kind(ToolKind::Read)
            .locations(vec![ToolCallLocation::new("/repo/file.rs")]),
    ));

    let emitted = fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "c1",
        ToolCallUpdateFields::new()
            .status(ToolCallStatus::Completed)
            .kind(ToolKind::Read)
            .locations(vec![ToolCallLocation::new("/repo/file.rs")]),
    )));

    assert!(ProjectionFixture::file_touches(&emitted).is_empty());
}

#[test]
fn finalized_file_touch_tombstones_are_bounded() {
    let mut fixture = ProjectionFixture::new();
    for index in 0..1025 {
        fixture.apply(SessionUpdate::ToolCall(
            ToolCall::new(format!("c{index}"), "Read file")
                .kind(ToolKind::Read)
                .status(ToolCallStatus::Completed)
                .locations(vec![ToolCallLocation::new(format!("/repo/{index}.rs"))]),
        ));
    }

    assert!(fixture.finalized_file_touch_count() <= 1024);
}

#[test]
fn in_progress_file_touches_are_bounded() {
    let mut fixture = ProjectionFixture::new();
    for index in 0..1025 {
        fixture.apply(SessionUpdate::ToolCall(
            ToolCall::new(format!("c{index}"), "Read file")
                .kind(ToolKind::Read)
                .locations(vec![ToolCallLocation::new(format!("/repo/{index}.rs"))]),
        ));
    }

    let active = fixture.active_file_touches();
    assert!(active.len() <= 1024);
    assert!(!active.iter().any(|id| id == "c0"));
    assert!(active.iter().any(|id| id == "c1024"));
}

#[test]
fn non_file_tool_call_emits_no_file_touched() {
    let mut fixture = ProjectionFixture::new();
    let tc = ToolCall::new("c1", "run a command")
        .kind(ToolKind::Execute)
        .locations(vec![ToolCallLocation::new("/repo/x")]);
    let emitted = fixture.apply(SessionUpdate::ToolCall(tc));
    assert!(ProjectionFixture::file_touches(&emitted).is_empty());
}

#[test]
fn thought_chunks_accumulate_into_a_thinking_block() {
    let mut fixture = ProjectionFixture::new();
    fixture.apply(ProjectionFixture::thought("plan"));
    fixture.apply(ProjectionFixture::thought("ning"));
    let messages = fixture.messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(
        messages[0],
        Message::Assistant {
            blocks: vec![AssistantBlock::Thinking("planning".to_string())],
        }
    );
}

#[test]
fn plan_update_replaces_the_single_plan_block() {
    let mut fixture = ProjectionFixture::new();
    fixture.apply(SessionUpdate::Plan(Plan::new(vec![PlanEntry::new(
        "step one",
        PlanEntryPriority::High,
        PlanEntryStatus::Pending,
    )])));
    fixture.apply(SessionUpdate::Plan(Plan::new(vec![PlanEntry::new(
        "step one",
        PlanEntryPriority::High,
        PlanEntryStatus::Completed,
    )])));
    let messages = fixture.messages();
    let blocks = match &messages[0] {
        Message::Assistant { blocks } => blocks,
        other => panic!("expected assistant, got {other:?}"),
    };
    assert_eq!(blocks.len(), 1);
    match &blocks[0] {
        AssistantBlock::Plan { steps } => {
            assert_eq!(steps.len(), 1);
            assert_eq!(steps[0].content, "step one");
            assert_eq!(steps[0].status, "completed");
        }
        other => panic!("expected plan, got {other:?}"),
    }
}

#[test]
fn tool_call_update_content_becomes_a_tool_result() {
    let mut fixture = ProjectionFixture::new();
    fixture.apply(SessionUpdate::ToolCall(ToolCall::new("c1", "run")));
    let fields = ToolCallUpdateFields::new()
        .status(ToolCallStatus::Completed)
        .content(vec![ToolCallContent::Content(Content::new(
            ContentBlock::Text(TextContent::new("hello output")),
        ))]);
    fixture.apply(SessionUpdate::ToolCallUpdate(ToolCallUpdate::new(
        "c1", fields,
    )));
    assert!(fixture.messages().iter().any(|m| matches!(
        m,
        Message::ToolResult { call_id, content, is_error: false }
            if call_id == "c1" && content == "hello output"
    )));
}

#[test]
fn tool_call_with_terminal_folds_to_pane_pointer_result() {
    let mut fixture = ProjectionFixture::new();
    let tc =
        ToolCall::new("c1", "Run").content(vec![ToolCallContent::Terminal(Terminal::new("t1"))]);
    fixture.apply(SessionUpdate::ToolCall(tc));
    assert!(fixture.messages().iter().any(|m| matches!(
        m,
        Message::ToolResult { call_id, content, .. }
            if call_id == "c1" && content.contains("pane")
    )));
}

#[test]
fn tool_call_with_terminal_and_text_prefers_text_output() {
    let mut fixture = ProjectionFixture::new();
    let tc = ToolCall::new("c1", "Run").content(vec![
        ToolCallContent::Terminal(Terminal::new("t1")),
        ToolCallContent::Content(Content::new(ContentBlock::Text(TextContent::new(
            "real output",
        )))),
    ]);
    fixture.apply(SessionUpdate::ToolCall(tc));
    assert!(fixture.messages().iter().any(|m| matches!(
        m,
        Message::ToolResult { call_id, content, .. }
            if call_id == "c1" && content == "real output"
    )));
}
