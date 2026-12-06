use agent_client_protocol::schema::v1::{AuthMethod, AuthMethodAgent};
use base64::Engine;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt};

use super::super::session::StartupSession;
use super::*;

struct AuthenticationAgent {
    calls: Arc<Mutex<Vec<String>>>,
    blocked: Option<&'static str>,
    notified: Option<mpsc::UnboundedSender<()>>,
    reply: Option<Arc<tokio::sync::Notify>>,
}

impl AuthenticationAgent {
    fn start(&self) -> (tokio::io::DuplexStream, tokio::task::JoinHandle<()>) {
        let (client, server) = tokio::io::duplex(8192);
        let calls = self.calls.clone();
        let blocked = self.blocked;
        let notified = self.notified.clone();
        let reply = self.reply.clone();
        let task = tokio::spawn(async move {
            let (reader, mut writer) = tokio::io::split(server);
            let mut reader = tokio::io::BufReader::new(reader);
            let mut line = String::new();
            let mut attempts = 0;
            loop {
                line.clear();
                if reader.read_line(&mut line).await.unwrap() == 0 {
                    break;
                }
                let request: serde_json::Value = serde_json::from_str(&line).unwrap();
                let method = request["method"].as_str().unwrap().to_string();
                calls.lock().unwrap().push(method.clone());
                if blocked == Some(method.as_str()) {
                    if let Some(notified) = &notified {
                        let _ = notified.send(());
                    }
                    if let Some(reply) = &reply {
                        reply.notified().await;
                    } else {
                        continue;
                    }
                }
                let authenticated = attempts >= 2;
                let result = match method.as_str() {
                    "authenticate" => {
                        assert_eq!(request["params"]["methodId"], "browser");
                        attempts += 1;
                        if attempts == 1 {
                            None
                        } else {
                            Some(serde_json::json!({}))
                        }
                    }
                    "session/new" if authenticated => {
                        Some(serde_json::json!({"sessionId": "provider-session"}))
                    }
                    "session/new" => None,
                    other => panic!("unexpected ACP method: {other}"),
                };
                let response = match result {
                    Some(result) => {
                        serde_json::json!({"jsonrpc": "2.0", "id": request["id"], "result": result})
                    }
                    None => {
                        serde_json::json!({"jsonrpc": "2.0", "id": request["id"], "error": {"code": -32000, "message": "Sign-in required"}})
                    }
                };
                writer
                    .write_all(serde_json::to_string(&response).unwrap().as_bytes())
                    .await
                    .unwrap();
                writer.write_all(b"\n").await.unwrap();
            }
        });
        (client, task)
    }
}

#[tokio::test]
async fn cancelling_an_unanswered_initialize_drains_without_publishing_a_session() {
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("initialized");
    let script = directory.path().join("agent.py");
    std::fs::write(&script, "import json,os,sys\nrequest=json.loads(sys.stdin.readline())\nassert request['method']=='initialize'\nopen(os.environ['TEST_INIT_FILE'],'w').write('ready')\nfor line in sys.stdin: pass\n").unwrap();
    let (stream, mut events) = broadcast::channel(8);
    let (wake, _) = mpsc::unbounded_channel();
    let (processes, _process_runtime) = ProcessRuntime::new(wake);
    let (projection, _receiver, _wake) = AcpProjectionSenders::open_test();
    let shared = Arc::new(AcpShared::with_projection(
        "cancel-initialize".into(),
        directory.path().to_path_buf(),
        ProcessId::new(),
        stream,
        processes,
        projection,
    ));
    let (_prompt_tx, prompts) = mpsc::unbounded_channel();
    let (_approval_tx, approvals) = mpsc::unbounded_channel();
    let (_config_tx, configs) = mpsc::unbounded_channel();
    let (_auth_tx, auths) = mpsc::unbounded_channel();
    let (_cancel_tx, cancels) = mpsc::unbounded_channel();
    let (close_tx, closes) = mpsc::unbounded_channel();
    let run = tokio::spawn(AcpDriver::run(
        "python3".into(),
        vec![script.to_string_lossy().into_owned()],
        vec![(
            "TEST_INIT_FILE".into(),
            marker.to_string_lossy().into_owned(),
        )],
        AcpMcpServers::default(),
        None,
        shared,
        AcpDriverInputs {
            prompts,
            approvals,
            configs,
            auths,
            cancels,
            closes,
        },
    ));
    tokio::time::timeout(std::time::Duration::from_secs(5), async {
        while !marker.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    close_tx.send(()).unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(2), run)
        .await
        .unwrap()
        .unwrap();
    while let Ok(event) = events.try_recv() {
        assert!(!matches!(event, ServiceMessage::AcpSessionCreated { .. }));
    }
}

#[tokio::test]
async fn setup_cancellation_interrupts_unanswered_session_creation_and_load() {
    for method in ["session/new", "session/load"] {
        let (notified, mut requests) = mpsc::unbounded_channel();
        let agent = AuthenticationAgent {
            calls: Arc::new(Mutex::new(Vec::new())),
            blocked: Some(method),
            notified: Some(notified),
            reply: None,
        };
        let (client, server) = agent.start();
        let (reader, writer) = tokio::io::split(client);
        let transport =
            agent_client_protocol::ByteStreams::new(writer.compat_write(), reader.compat());
        let (stream, mut events) = broadcast::channel(8);
        let (wake, _) = mpsc::unbounded_channel();
        let (processes, _process_runtime) = ProcessRuntime::new(wake);
        let shared = Arc::new(AcpShared::new(
            "canonical-session".into(),
            PathBuf::from("/tmp"),
            ProcessId::new(),
            stream,
            processes,
        ));
        let (_auth_tx, mut auths) = mpsc::unbounded_channel();
        let (_cancel_tx, mut cancels) = mpsc::unbounded_channel();
        let (close_tx, mut closes) = mpsc::unbounded_channel();
        let close = tokio::spawn(async move {
            requests.recv().await.unwrap();
            close_tx.send(()).unwrap();
        });
        let connection = Client
            .builder()
            .connect_with(transport, async move |connection| {
                let mut startup = StartupSession::new(shared, connection, Vec::new());
                let resume = if method == "session/load" {
                    Some("saved-session".into())
                } else {
                    None
                };
                let error = startup
                    .establish(resume, true, &[], &mut auths, &mut cancels, &mut closes)
                    .await
                    .unwrap_err();
                assert_eq!(error, "ACP session startup cancelled");
                Ok(())
            });
        tokio::time::timeout(std::time::Duration::from_secs(2), connection)
            .await
            .unwrap()
            .unwrap();
        close.await.unwrap();
        server.await.unwrap();
        assert_eq!(*agent.calls.lock().unwrap(), [method]);
        assert!(events.try_recv().is_err());
    }
}

#[tokio::test]
async fn authentication_retries_without_creating_or_publishing_duplicate_sessions() {
    let agent = AuthenticationAgent {
        calls: Arc::new(Mutex::new(Vec::new())),
        blocked: None,
        notified: None,
        reply: None,
    };
    let (client, server) = agent.start();
    let (reader, writer) = tokio::io::split(client);
    let transport = agent_client_protocol::ByteStreams::new(writer.compat_write(), reader.compat());
    let (stream, mut events) = broadcast::channel(8);
    let (wake, _) = mpsc::unbounded_channel();
    let (processes, _process_runtime) = ProcessRuntime::new(wake);
    let (projection, receiver, mut wake_rx) = AcpProjectionSenders::open_test();
    let shared = Arc::new(AcpShared::with_projection(
        "canonical-session".into(),
        PathBuf::from("/tmp"),
        ProcessId::new(),
        stream,
        processes,
        projection,
    ));
    let (auth_tx, mut auths) = mpsc::unbounded_channel();
    let (_cancel_tx, mut cancels) = mpsc::unbounded_channel();
    let (_close_tx, mut closes) = mpsc::unbounded_channel();
    auth_tx.send("unadvertised".into()).unwrap();
    let choices = tokio::spawn(async move {
        while wake_rx.recv().await.is_some() {
            while let Some(event) = receiver.try_recv() {
                match event {
                    crate::acp::AcpProjectionEvent::Status(
                        AgentRunStatus::AuthenticationRequired { pending: false, .. },
                    ) => {
                        let _ = auth_tx.send("browser".into());
                    }
                    crate::acp::AcpProjectionEvent::Status(AgentRunStatus::Starting) => {
                        return;
                    }
                    _ => {}
                }
            }
        }
    });
    let connection = Client
        .builder()
        .connect_with(transport, async move |connection| {
            let methods = vec![AuthMethod::Agent(AuthMethodAgent::new(
                "browser", "Sign in",
            ))];
            let mut startup = StartupSession::new(shared, connection, methods);
            let id = startup
                .establish(None, false, &[], &mut auths, &mut cancels, &mut closes)
                .await
                .unwrap();
            assert_eq!(id.to_string(), "provider-session");
            Ok(())
        });
    tokio::time::timeout(std::time::Duration::from_secs(5), connection)
        .await
        .unwrap()
        .unwrap();
    server.await.unwrap();
    choices.await.unwrap();
    assert_eq!(
        *agent.calls.lock().unwrap(),
        ["session/new", "authenticate", "authenticate", "session/new"]
    );
    let event = events.try_recv().unwrap();
    assert!(
        matches!(event, ServiceMessage::AcpSessionCreated { acp_session_id, .. } if acp_session_id == "provider-session")
    );
    assert!(events.try_recv().is_err());
}

#[tokio::test]
async fn setup_cancellation_interrupts_an_authentication_request_that_does_not_answer() {
    let (notified, mut requests) = mpsc::unbounded_channel();
    let agent = AuthenticationAgent {
        calls: Arc::new(Mutex::new(Vec::new())),
        blocked: Some("authenticate"),
        notified: Some(notified),
        reply: None,
    };
    let (client, server) = agent.start();
    let (reader, writer) = tokio::io::split(client);
    let transport = agent_client_protocol::ByteStreams::new(writer.compat_write(), reader.compat());
    let (stream, mut events) = broadcast::channel(8);
    let (wake, _) = mpsc::unbounded_channel();
    let (processes, _process_runtime) = ProcessRuntime::new(wake);
    let shared = Arc::new(AcpShared::new(
        "canonical-session".into(),
        PathBuf::from("/tmp"),
        ProcessId::new(),
        stream,
        processes,
    ));
    let (auth_tx, mut auths) = mpsc::unbounded_channel();
    let (_cancel_tx, mut cancels) = mpsc::unbounded_channel();
    let (close_tx, mut closes) = mpsc::unbounded_channel();
    auth_tx.send("browser".into()).unwrap();
    let close = tokio::spawn(async move {
        requests.recv().await.unwrap();
        close_tx.send(()).unwrap();
    });
    let connection = Client
        .builder()
        .connect_with(transport, async move |connection| {
            let methods = vec![AuthMethod::Agent(AuthMethodAgent::new(
                "browser", "Sign in",
            ))];
            let mut startup = StartupSession::new(shared, connection, methods);
            let error = startup
                .establish(None, false, &[], &mut auths, &mut cancels, &mut closes)
                .await
                .unwrap_err();
            assert_eq!(error, "authentication cancelled");
            Ok(())
        });
    tokio::time::timeout(std::time::Duration::from_secs(5), connection)
        .await
        .unwrap()
        .unwrap();
    close.await.unwrap();
    server.await.unwrap();
    assert_eq!(
        *agent.calls.lock().unwrap(),
        ["session/new", "authenticate"]
    );
    assert!(events.try_recv().is_err());
}

#[test]
fn stderr_tail_shows_last_lines_and_skips_blanks() {
    let tail: VecDeque<String> = [
        "npm warn old",
        "",
        "npm error 403 Forbidden",
        "   ",
        "Blocked by Security Policy",
    ]
    .iter()
    .map(|line| line.to_string())
    .collect();
    let tail = AcpStderrTail(Mutex::new(tail));
    assert_eq!(
        tail.detail(2),
        "\n\nnpm error 403 Forbidden\nBlocked by Security Policy"
    );
}

#[test]
fn stderr_tail_is_empty_without_output() {
    let blanks: VecDeque<String> = ["", "   "].iter().map(|line| line.to_string()).collect();
    assert!(AcpStderrTail(Mutex::new(blanks)).detail(8).is_empty());
    assert!(AcpStderrTail::default().detail(8).is_empty());
}

#[tokio::test]
async fn prompt_content_embeds_supported_images() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("image.png");
    std::fs::write(&path, b"png").unwrap();
    let attachment = AgentAttachment {
        path: path.to_string_lossy().into_owned(),
        name: "image.png".into(),
        mime_type: "image/png".into(),
        size: 3,
    };
    let mut capabilities = PromptCapabilities::default();
    capabilities.image = true;

    let blocks = AcpDriver
        .prompt_content_blocks("inspect", None, &[attachment], &capabilities)
        .await;

    assert!(matches!(&blocks[0], ContentBlock::Text(text) if text.text == "inspect"));
    assert!(matches!(
        &blocks[1],
        ContentBlock::Image(image)
            if image.data == base64::engine::general_purpose::STANDARD.encode(b"png")
                && image.mime_type == "image/png"
    ));
}

#[tokio::test]
async fn prompt_content_links_files_without_media_capability() {
    let attachment = AgentAttachment {
        path: "/tmp/report.txt".into(),
        name: "report.txt".into(),
        mime_type: "text/plain".into(),
        size: 12,
    };

    let blocks = AcpDriver
        .prompt_content_blocks("", None, &[attachment], &PromptCapabilities::default())
        .await;

    assert!(matches!(
        &blocks[0],
        ContentBlock::ResourceLink(link)
            if link.name == "report.txt" && link.uri == "file:///tmp/report.txt"
    ));
}

#[tokio::test]
async fn prompt_content_links_supported_media_above_embed_limit() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("large.png");
    std::fs::File::create(&path)
        .unwrap()
        .set_len(AcpDriver::PROMPT_MEDIA_FILE_LIMIT + 1)
        .unwrap();
    let attachment = AgentAttachment {
        path: path.to_string_lossy().into_owned(),
        name: "large.png".into(),
        mime_type: "image/png".into(),
        size: AcpDriver::PROMPT_MEDIA_FILE_LIMIT + 1,
    };
    let mut capabilities = PromptCapabilities::default();
    capabilities.image = true;

    let blocks = AcpDriver
        .prompt_content_blocks("", None, &[attachment], &capabilities)
        .await;

    assert!(matches!(
        &blocks[0],
        ContentBlock::ResourceLink(link)
            if link.name == "large.png"
                && link.size == i64::try_from(AcpDriver::PROMPT_MEDIA_FILE_LIMIT + 1).ok()
    ));
}

#[test]
fn acp_display_name_prefers_title_then_name() {
    let titled = Implementation::new("antigravity", "1.0").title("Antigravity");
    assert_eq!(
        AcpAgentInfo(Some(&titled)).display_name().as_deref(),
        Some("Antigravity")
    );

    let named = Implementation::new("claude-code-acp", "1.0");
    assert_eq!(
        AcpAgentInfo(Some(&named)).display_name().as_deref(),
        Some("claude-code-acp")
    );
}

#[test]
fn acp_display_name_ignores_blank_metadata() {
    let blank_title = Implementation::new("codex-acp", "1.0").title("   ");
    assert_eq!(
        AcpAgentInfo(Some(&blank_title)).display_name().as_deref(),
        Some("codex-acp")
    );

    let blank = Implementation::new("   ", "1.0");
    assert_eq!(AcpAgentInfo(Some(&blank)).display_name(), None);
    assert_eq!(AcpAgentInfo(None).display_name(), None);
}

#[test]
fn acp_agent_info_is_replayable_without_a_subscriber() {
    let mut harness = ProjectionHarness::new(1);
    harness.shared.projection.agent_info("Antigravity".into());
    harness.update();

    let name = harness
        .app
        .world()
        .entity(harness.entity)
        .get::<crate::acp::AcpAgentName>()
        .unwrap();
    assert_eq!(name.0.as_deref(), Some("Antigravity"));
}

#[test]
fn session_configs_preserve_categorized_grouped_selector() {
    let config = SessionConfigOption::select(
        "llm",
        "Language model",
        "opus",
        vec![SessionConfigSelectGroup::new(
            "anthropic",
            "Anthropic",
            vec![
                SessionConfigSelectOption::new("sonnet", "Claude Sonnet"),
                SessionConfigSelectOption::new("opus", "Claude Opus").description("Most capable"),
            ],
        )],
    )
    .category(SessionConfigOptionCategory::Model);

    let configs = crate::acp::AcpSessionConfigs::from_acp(&[config], None);
    let info = &configs.0[0];

    assert_eq!(info.config_id.as_deref(), Some("llm"));
    assert_eq!(info.category.as_deref(), Some("model"));
    assert_eq!(info.current_value, "opus");
    assert_eq!(info.values.len(), 2);
    assert_eq!(info.values[1].name, "Claude Opus");
    assert_eq!(info.values[1].group.as_deref(), Some("Anthropic"));
    assert_eq!(info.values[1].description.as_deref(), Some("Most capable"));
}

#[test]
fn session_configs_do_not_infer_category_from_id() {
    let config = SessionConfigOption::select(
        "model",
        "Runtime",
        "gpt-5",
        vec![SessionConfigSelectOption::new("gpt-5", "GPT-5")],
    );

    let configs = crate::acp::AcpSessionConfigs::from_acp(&[config], None);
    let info = &configs.0[0];

    assert_eq!(info.config_id.as_deref(), Some("model"));
    assert_eq!(info.category, None);
    assert_eq!(info.current_value, "gpt-5");
}

#[test]
fn session_configs_include_legacy_session_modes() {
    let modes = SessionModeState::new(
        "ask",
        vec![
            SessionMode::new("ask", "Ask"),
            SessionMode::new("auto", "Auto Allow").description("Approve tool calls"),
        ],
    );

    let configs = crate::acp::AcpSessionConfigs::from_acp(&[], Some(&modes));
    let info = &configs.0[0];

    assert_eq!(info.config_id, None);
    assert_eq!(info.category.as_deref(), Some("mode"));
    assert_eq!(info.current_value, "ask");
    assert_eq!(info.values.len(), 2);
    assert_eq!(info.values[1].name, "Auto Allow");
    assert_eq!(
        info.values[1].description.as_deref(),
        Some("Approve tool calls")
    );
}

#[test]
fn categorized_mode_suppresses_legacy_duplicate() {
    let legacy = SessionModeState::new("ask", vec![SessionMode::new("ask", "Ask")]);
    let config = SessionConfigOption::select(
        "approval",
        "Permissions",
        "auto",
        vec![
            SessionConfigSelectOption::new("ask", "Ask"),
            SessionConfigSelectOption::new("auto", "Auto Allow"),
        ],
    )
    .category(SessionConfigOptionCategory::Mode);

    let configs = crate::acp::AcpSessionConfigs::from_acp(&[config], Some(&legacy));
    let info = &configs.0[0];

    assert_eq!(configs.0.len(), 1);
    assert_eq!(info.config_id.as_deref(), Some("approval"));
    assert_eq!(info.current_value, "auto");
    assert_eq!(info.values.len(), 2);
}

#[test]
fn config_selection_result_publishes_request_identity() {
    let (stream_tx, mut stream_rx) = broadcast::channel(2);
    let (wake, _) = mpsc::unbounded_channel();
    let (processes, _process_runtime) = ProcessRuntime::new(wake);
    let shared = AcpShared::new(
        "s1".into(),
        PathBuf::from("/tmp"),
        ProcessId::new(),
        stream_tx,
        processes,
    );
    shared.publish_config_selection_result(9, Some("approval"), "auto", true);

    match stream_rx.try_recv().expect("selection result") {
        ServiceMessage::AcpSessionConfigSelectionResult {
            sid,
            request_id,
            config_id,
            value,
            succeeded,
        } => {
            assert_eq!(sid, "s1");
            assert_eq!(request_id, 9);
            assert_eq!(config_id.as_deref(), Some("approval"));
            assert_eq!(value, "auto");
            assert!(succeeded);
        }
        other => panic!("expected ACP config selection result, got {other:?}"),
    }
}

#[test]
fn selected_config_uses_cached_options_when_set_response_is_empty() {
    let mut harness = ProjectionHarness::new(4);
    let config = SessionConfigOption::select(
        "approval",
        "Permissions",
        "ask",
        vec![
            SessionConfigSelectOption::new("ask", "Ask"),
            SessionConfigSelectOption::new("auto", "Auto Allow"),
        ],
    )
    .category(SessionConfigOptionCategory::Mode);
    harness.shared.projection.config_state(AcpConfigStateInput {
        config_options: vec![config],
        modes: None,
    });
    harness.update();
    let _ = harness.stream.try_recv();

    harness
        .shared
        .projection
        .selected_config(AcpSelectedConfigInput {
            config_id: Some("approval".into()),
            value: "auto".into(),
            config_options: Vec::new(),
        });
    harness.update();

    match harness.stream.try_recv().expect("selected config update") {
        ServiceMessage::AcpSessionConfigState { configs, .. } => {
            assert_eq!(configs[0].current_value, "auto");
            assert_eq!(configs[0].values.len(), 2);
        }
        other => panic!("expected ACP config state, got {other:?}"),
    }
}

#[test]
fn acp_config_state_is_replayable_without_a_subscriber() {
    let mut harness = ProjectionHarness::new(1);
    let config = SessionConfigOption::select(
        "model",
        "Model",
        "sonnet",
        vec![SessionConfigSelectOption::new("sonnet", "Claude Sonnet")],
    )
    .category(SessionConfigOptionCategory::Model);

    harness.shared.projection.config_state(AcpConfigStateInput {
        config_options: vec![config],
        modes: None,
    });
    harness.update();

    let configs = harness
        .app
        .world()
        .entity(harness.entity)
        .get::<crate::acp::AcpSessionConfigs>()
        .unwrap();
    assert_eq!(configs.0[0].current_value, "sonnet");
    assert_eq!(configs.0[0].values[0].name, "Claude Sonnet");
}

#[test]
fn history_replay_emits_only_the_final_snapshot() {
    let mut harness = ProjectionHarness::new(64);
    harness.shared.projection.begin_history_replay();
    harness.update();

    harness
        .shared
        .projection
        .session_update(SessionUpdate::UserMessageChunk(ContentChunk::new(
            ContentBlock::Text(TextContent::new("hello")),
        )));
    harness.update();
    assert!(matches!(
        harness.stream.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
    for _ in 0..300 {
        harness
            .shared
            .projection
            .session_update(SessionUpdate::AgentMessageChunk(ContentChunk::new(
                ContentBlock::Text(TextContent::new("x")),
            )));
    }
    harness.update();

    assert!(matches!(
        harness.stream.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
    harness.shared.projection.finish_history_replay(true);
    harness.update();

    let ServiceMessage::Shared(SharedEvent::AgentMessagesSnapshot { messages, .. }) =
        harness.stream.try_recv().expect("final snapshot")
    else {
        panic!("expected snapshot");
    };
    assert_eq!(messages.len(), 2);
    assert!(matches!(
        &messages[1],
        Message::Assistant { blocks }
            if matches!(blocks.as_slice(), [AssistantBlock::Text(text)] if text.len() == 300)
    ));
    assert!(matches!(
        harness.stream.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
}

#[test]
fn failed_history_replay_discards_partial_transcript() {
    let mut harness = ProjectionHarness::new(64);
    harness.shared.projection.begin_history_replay();
    harness.update();
    harness
        .shared
        .projection
        .session_update(SessionUpdate::UserMessageChunk(ContentChunk::new(
            ContentBlock::Text(TextContent::new("partial")),
        )));
    harness.update();
    assert!(matches!(
        harness.stream.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));

    harness.shared.projection.finish_history_replay(false);
    harness.update();

    assert!(harness.messages().is_empty());
    let ServiceMessage::Shared(SharedEvent::AgentMessagesSnapshot { messages, .. }) =
        harness.stream.try_recv().expect("clearing snapshot")
    else {
        panic!("expected snapshot");
    };
    assert!(messages.is_empty());
    assert!(matches!(
        harness.stream.try_recv(),
        Err(broadcast::error::TryRecvError::Empty)
    ));
}

#[test]
fn approval_details_fall_back_to_projected_tool_call() {
    let mut harness = ProjectionHarness::new(4);
    harness.shared.projection.session_update(
        agent_client_protocol::schema::v1::SessionUpdate::ToolCall(
            ToolCall::new("call-1", "vmux.run")
                .raw_input(serde_json::json!({"command": "echo hi", "focus": true})),
        ),
    );
    harness.update();
    let request = RequestPermissionRequest::new(
        "session-1",
        agent_client_protocol::schema::v1::ToolCallUpdate::new(
            "call-1",
            ToolCallUpdateFields::new(),
        ),
        Vec::new(),
    );

    assert_eq!(
        harness.approval_details(ApprovalDetailsQuery::from_request(&request)),
        Some((
            "vmux.run".to_string(),
            r#"{"command":"echo hi","focus":true}"#.to_string(),
        ))
    );
}

#[test]
fn approval_details_prefer_permission_request_fields() {
    let mut harness = ProjectionHarness::new(4);
    harness.shared.projection.session_update(
        agent_client_protocol::schema::v1::SessionUpdate::ToolCall(
            ToolCall::new("call-1", "old").raw_input(serde_json::json!({"command": "old"})),
        ),
    );
    harness.update();
    let request = RequestPermissionRequest::new(
        "session-1",
        agent_client_protocol::schema::v1::ToolCallUpdate::new(
            "call-1",
            ToolCallUpdateFields::new()
                .title("new")
                .raw_input(serde_json::json!({"command": "new"})),
        ),
        Vec::new(),
    );

    assert_eq!(
        harness.approval_details(ApprovalDetailsQuery::from_request(&request)),
        Some(("new".to_string(), r#"{"command":"new"}"#.to_string(),))
    );
}

#[test]
fn approval_details_reject_missing_tool_identity() {
    let mut harness = ProjectionHarness::new(4);
    let request = RequestPermissionRequest::new(
        "session-1",
        agent_client_protocol::schema::v1::ToolCallUpdate::new(
            "call-1",
            ToolCallUpdateFields::new(),
        ),
        Vec::new(),
    );

    let query = ApprovalDetailsQuery::from_request(&request);
    assert_eq!(harness.approval_details(query.clone()), None);
    assert_eq!(query.fallback(), ("Use tool".to_string(), "{}".to_string()));
}

#[test]
fn approval_details_use_kind_when_request_has_arguments_but_no_title() {
    let request = RequestPermissionRequest::new(
        "session-1",
        agent_client_protocol::schema::v1::ToolCallUpdate::new(
            "call-1",
            ToolCallUpdateFields::new()
                .kind(ToolKind::Execute)
                .raw_input(serde_json::json!({"command": "echo hi"})),
        ),
        Vec::new(),
    );

    assert_eq!(
        ApprovalDetailsQuery::from_request(&request).fallback(),
        (
            "Execute command".to_string(),
            r#"{"command":"echo hi"}"#.to_string(),
        )
    );
}

#[test]
fn approval_details_wait_for_preceding_tool_call_projection() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    runtime.block_on(async {
        let mut harness = ProjectionHarness::new(2);
        let request = RequestPermissionRequest::new(
            "session-1",
            agent_client_protocol::schema::v1::ToolCallUpdate::new(
                "call-1",
                ToolCallUpdateFields::new()
                    .kind(ToolKind::Execute)
                    .raw_input(serde_json::json!({"command": "echo hi"})),
            ),
            Vec::new(),
        );
        let waiting = {
            let shared = Arc::clone(&harness.shared);
            tokio::spawn(
                async move { AcpDriver::resolve_approval_details(&request, &shared).await },
            )
        };

        tokio::task::yield_now().await;
        harness.update();
        harness
            .shared
            .projection
            .session_update(SessionUpdate::ToolCall(
                ToolCall::new("call-1", "vmux.run")
                    .raw_input(serde_json::json!({"command": "echo hi"})),
            ));
        harness.update();
        tokio::task::yield_now().await;
        harness.update();

        assert_eq!(
            waiting.await.unwrap(),
            Some((
                "vmux.run".to_string(),
                r#"{"command":"echo hi"}"#.to_string(),
            ))
        );
    });
}

#[test]
fn native_choice_tool_is_always_permissionless() {
    assert!(AcpDriver::is_permissionless_tool("request_user_choice"));
    assert!(!AcpDriver::is_permissionless_tool(
        "mcp__vmux__request_user_choice"
    ));
    assert!(!AcpDriver::is_permissionless_tool(
        "other_request_user_choice"
    ));
}

#[test]
fn knowledge_read_tools_are_always_permissionless() {
    assert!(AcpDriver::is_permissionless_tool("list_knowledge"));
    assert!(AcpDriver::is_permissionless_tool("outline_knowledge"));
    assert!(AcpDriver::is_permissionless_tool("search_knowledge"));
    assert!(AcpDriver::is_permissionless_tool("read_knowledge"));
    assert!(!AcpDriver::is_permissionless_tool(
        "mcp__vmux__search_knowledge"
    ));
    assert!(!AcpDriver::is_permissionless_tool("write_knowledge"));
    assert!(!AcpDriver::is_permissionless_tool("patch_knowledge"));
    assert!(!AcpDriver::is_permissionless_tool("other_search_knowledge"));
}

#[tokio::test]
async fn requested_resume_loads_only_when_supported() {
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let loaded = AcpDriver
        .load_requested_session(Some("resume-1".into()), true, |sid| {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async move {
                assert_eq!(sid.to_string(), "resume-1");
                Ok::<(), &'static str>(())
            }
        })
        .await;
    assert_eq!(loaded.unwrap().unwrap().to_string(), "resume-1");
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);

    let skipped = AcpDriver
        .load_requested_session(Some("resume-2".into()), false, |_| {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async { Ok::<(), &'static str>(()) }
        })
        .await;
    assert!(skipped.is_err());
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn failed_requested_resume_reports_the_provider_error() {
    let loaded = AcpDriver
        .load_requested_session(Some("stale".into()), true, |_| async {
            Err::<(), &'static str>("missing")
        })
        .await;
    assert_eq!(
        loaded.unwrap_err(),
        "session/load failed for stale: missing"
    );
}

#[tokio::test]
async fn ensure_session_creates_once_then_reuses_id() {
    let calls = std::sync::atomic::AtomicUsize::new(0);
    let mut session_id = None;
    let (created_id, created) = AcpDriver
        .ensure_session(&mut session_id, || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async { Ok::<SessionId, ()>(SessionId::new("created")) }
        })
        .await
        .unwrap();
    assert!(created);
    assert_eq!(created_id.to_string(), "created");

    let (reused_id, created) = AcpDriver
        .ensure_session(&mut session_id, || {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            async { Ok::<SessionId, ()>(SessionId::new("unexpected")) }
        })
        .await
        .unwrap();
    assert!(!created);
    assert_eq!(reused_id.to_string(), "created");
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[tokio::test]
async fn failed_session_creation_remains_retryable() {
    let mut session_id = None;
    let result = AcpDriver
        .ensure_session(&mut session_id, || async {
            Err::<SessionId, &'static str>("create failed")
        })
        .await;
    assert_eq!(result.unwrap_err(), "create failed");
    assert!(session_id.is_none());
}

#[test]
fn prompt_completion_cancel_wins() {
    assert_eq!(
        PromptCompletion {
            cancelled: false,
            error: None,
        }
        .status(),
        AgentRunStatus::Idle
    );
    assert_eq!(
        PromptCompletion {
            cancelled: false,
            error: Some("boom".into()),
        }
        .status(),
        AgentRunStatus::Errored("boom".into())
    );
    assert_eq!(
        PromptCompletion {
            cancelled: true,
            error: Some("boom".into()),
        }
        .status(),
        AgentRunStatus::Interrupted
    );
}

#[test]
fn private_context_wraps_wire_prompt_without_changing_display_text() {
    let wire = AgentPromptEnvelope::compose("continue here", Some("prior conversation"));

    assert!(AgentPromptEnvelope::new(&wire).has_private_context());
    assert!(wire.contains("prior conversation"));
    assert!(wire.ends_with("continue here"));
    assert_eq!(AgentPromptEnvelope::compose("plain", None), "plain");
}

#[test]
fn pick_permission_option_preserves_decision_scope() {
    let opt = |id: &str, kind: PermissionOptionKind| {
        PermissionOption::new(id.to_string(), id.to_string(), kind)
    };
    let opts = vec![
        opt("once", PermissionOptionKind::AllowOnce),
        opt("always", PermissionOptionKind::AllowAlways),
        opt("rej", PermissionOptionKind::RejectOnce),
    ];
    assert_eq!(
        AcpPermissionOptions(&opts)
            .select(ApprovalDecision::Allow)
            .unwrap()
            .to_string(),
        "once"
    );
    assert_eq!(
        AcpPermissionOptions(&opts)
            .select(ApprovalDecision::AllowAlways)
            .unwrap()
            .to_string(),
        "always"
    );
    assert_eq!(
        AcpPermissionOptions(&opts)
            .select(ApprovalDecision::Deny)
            .unwrap()
            .to_string(),
        "rej"
    );

    let always_only = vec![
        opt("aa", PermissionOptionKind::AllowAlways),
        opt("ra", PermissionOptionKind::RejectAlways),
    ];
    assert_eq!(
        AcpPermissionOptions(&always_only).select(ApprovalDecision::Allow),
        None
    );
    assert_eq!(
        AcpPermissionOptions(&[opt("once", PermissionOptionKind::AllowOnce)])
            .select(ApprovalDecision::AllowAlways),
        None
    );
}

#[test]
fn file_scope_rejects_escape() {
    let scope = AcpFsScope {
        cwd: PathBuf::from("/work"),
    };
    assert_eq!(
        scope.resolve(std::path::Path::new("/work/a.rs")),
        Some(PathBuf::from("/work/a.rs"))
    );
    assert!(scope.resolve(std::path::Path::new("/etc/passwd")).is_none());
    assert!(
        scope
            .resolve(std::path::Path::new("/work/../etc/passwd"))
            .is_none()
    );
}

#[test]
fn file_contents_honor_line_and_limit() {
    let text = AcpFileContents("a\nb\nc\nd".into());
    assert_eq!(text.slice(None, None), "a\nb\nc\nd");
    assert_eq!(text.slice(Some(2), None), "b\nc\nd");
    assert_eq!(text.slice(Some(2), Some(2)), "b\nc");
    assert_eq!(text.slice(Some(10), Some(2)), "");
}

#[test]
fn stale_prompt_completion_does_not_reset_active_prompt_or_cancel_flag() {
    let mut harness = ProjectionHarness::new(16);
    let gen1 = harness.shared.begin_prompt();
    harness.update();
    let gen2 = harness.shared.begin_prompt();
    harness.update();
    assert_eq!(gen1 + 1, gen2);

    harness
        .shared
        .projection
        .approval_requested(RemoteApproval {
            call_id: "call-2".into(),
            name: "run".into(),
            args: vmux_api::json::JsonValue::Object(Vec::new()),
        });
    harness.update();
    while harness.stream.try_recv().is_ok() {}

    harness
        .shared
        .cancel_requested
        .store(true, std::sync::atomic::Ordering::SeqCst);

    assert!(
        !harness
            .shared
            .finish_prompt(gen1, Some("stale error".into()))
    );
    harness.update();

    assert!(
        harness
            .shared
            .cancel_requested
            .load(std::sync::atomic::Ordering::SeqCst)
    );
    assert_eq!(
        harness
            .app
            .world()
            .entity(harness.entity)
            .get::<crate::acp::AcpRunState>()
            .unwrap()
            .0,
        AgentRunStatus::Streaming
    );
    assert!(
        harness
            .app
            .world()
            .entity(harness.entity)
            .get::<crate::acp::AcpApprovalState>()
            .unwrap()
            .0
            .is_some()
    );
    assert!(harness.stream.try_recv().is_err());

    assert!(harness.shared.finish_prompt(gen2, None));
    harness.update();

    assert!(
        !harness
            .shared
            .cancel_requested
            .load(std::sync::atomic::Ordering::SeqCst)
    );
    assert_eq!(
        harness
            .app
            .world()
            .entity(harness.entity)
            .get::<crate::acp::AcpRunState>()
            .unwrap()
            .0,
        AgentRunStatus::Interrupted
    );
}
