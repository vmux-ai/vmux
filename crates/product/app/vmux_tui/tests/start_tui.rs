#![cfg(feature = "runtime")]

use std::fs;
use std::mem;
use std::path::Path;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::json::JsonValue;
use vmux_api::protocol::{
    AcpProviderSession, AcpSessionConfig, AcpSessionConfigValue, AgentRunStatus, ApprovalDecision,
    ClientMessage, ServiceMessage, SharedEvent, SharedMessage,
};
use vmux_api::session::{AssistantBlock, Message};
use vmux_ecs::{PagePresented, UiReceiveRaw, UiSurface};
use vmux_transport::{ServiceConnected, ServiceInbound, ServiceRequest};
use vmux_tui::start_tui::{
    Page, START_PAGE_URL, START_PERMISSIONS, StartInitRequest, StartTuiPlugin,
};
use vmux_ui::tui::{
    CellGrid, TuiAnimationActive, TuiKeyCode, TuiKeyEvent, TuiKeyModifiers, TuiPage, TuiPageMount,
    TuiPlugin, TuiSession, TuiTerminalInput,
};

#[derive(Resource, Default)]
struct RecordedRequests(Vec<ClientMessage>);

fn record_requests(
    mut reader: MessageReader<ServiceRequest>,
    mut recorded: ResMut<RecordedRequests>,
) {
    for request in reader.read() {
        recorded.0.push(request.0.clone());
    }
}

fn spawn_start_app(workspace: &Path) -> (App, Entity) {
    let mut app = App::new();
    app.init_resource::<RecordedRequests>()
        .add_plugins((TuiPlugin::headless(100, 32), StartTuiPlugin))
        .add_systems(Last, record_requests);
    app.world_mut().spawn(ServiceConnected);
    let mut surface = UiSurface::new(START_PAGE_URL, "Start", START_PERMISSIONS).owning_subtree();
    surface.metadata.url = START_PAGE_URL.to_string();
    let page = app
        .world_mut()
        .spawn((
            surface,
            PagePresented,
            (TuiPage::default(), TuiPageMount(Page as fn() -> _)),
        ))
        .id();
    let init = StartInitRequest {
        workspace: workspace.to_string_lossy().into_owned(),
        agent: Some("claude".to_string()),
        ..StartInitRequest::default()
    };
    app.world_mut().write_message(UiReceiveRaw::from_event(
        page,
        START_PAGE_URL,
        (1, 1, 1),
        &init,
    ));
    for _ in 0..4 {
        app.update();
    }
    (app, page)
}

fn frame_text(app: &mut App) -> String {
    let world = app.world_mut();
    let mut query = world.query_filtered::<&CellGrid, With<TuiSession>>();
    let grid = query.iter(world).next().expect("CellGrid missing");
    String::from(grid)
}

fn type_text(app: &mut App, text: &str) {
    for ch in text.chars() {
        app.world_mut()
            .write_message(TuiTerminalInput::Key(TuiKeyEvent::from(TuiKeyCode::Char(
                ch,
            ))));
    }
    app.update();
}

fn press_key(app: &mut App, key: TuiKeyEvent) -> Option<AppExit> {
    app.world_mut().write_message(TuiTerminalInput::Key(key));
    for _ in 0..3 {
        app.update();
        if let Some(exit) = app.should_exit() {
            return Some(exit);
        }
    }
    None
}

fn drain_requests(app: &mut App) -> Vec<ClientMessage> {
    mem::take(&mut app.world_mut().resource_mut::<RecordedRequests>().0)
}

#[test]
fn start_tui_welcome_prompt_stream_approval_cancel_and_exit_lifecycle() {
    let workspace = vmux_test::TempDir::new("vmux-tui-start").unwrap();
    fs::create_dir_all(workspace.path().join(".git")).unwrap();
    fs::write(
        workspace.path().join(".git/HEAD"),
        "ref: refs/heads/feat/acp-start\n",
    )
    .unwrap();
    fs::write(workspace.path().join("Cargo.toml"), "[package]\n").unwrap();

    let (mut app, _page) = spawn_start_app(workspace.path());

    let initial_requests = drain_requests(&mut app);
    assert!(
        initial_requests
            .iter()
            .any(|msg| matches!(msg, ClientMessage::ListAcpSessions { agent_id, .. } if agent_id == "claude")),
        "expected ListAcpSessions on init, got: {initial_requests:?}"
    );

    app.world_mut()
        .write_message(ServiceInbound(ServiceMessage::AcpSessionCatalog {
            request_id: 1,
            agent_id: "claude".to_string(),
            agent_name: "Claude Code".to_string(),
            supported: true,
            sessions: vec![AcpProviderSession {
                id: "acp-prev-1".to_string(),
                cwd: workspace.path().to_string_lossy().into_owned(),
                title: "Refactor TUI renderer".to_string(),
                updated_at: "2m ago".to_string(),
            }],
            error: None,
        }));
    for _ in 0..3 {
        app.update();
    }

    let welcome = frame_text(&mut app);
    assert!(
        welcome.contains("VMUX START"),
        "missing welcome header:\n{welcome}"
    );
    assert!(
        welcome.contains("git:feat/acp-start"),
        "missing git branch pill:\n{welcome}"
    );
    assert!(
        welcome.contains("Refactor TUI renderer"),
        "missing recent session:\n{welcome}"
    );
    assert!(
        !welcome.contains("Loading"),
        "welcome must not render literal Loading text:\n{welcome}"
    );

    type_text(&mut app, "inspect @Cargo");
    app.update();
    app.update();
    let with_files = frame_text(&mut app);
    assert!(
        with_files.contains("@Cargo.toml"),
        "expected @ file completion popover:\n{with_files}"
    );

    press_key(&mut app, TuiKeyEvent::from(TuiKeyCode::Esc));
    type_text(&mut app, "fix the failing test");
    press_key(&mut app, TuiKeyEvent::from(TuiKeyCode::Enter));

    let after_submit = drain_requests(&mut app);
    let sid = after_submit
        .iter()
        .find_map(|msg| match msg {
            ClientMessage::SpawnAcpAgent { sid, agent_id, .. } if agent_id == "claude" => {
                Some(sid.clone())
            }
            _ => None,
        })
        .expect("expected SpawnAcpAgent after submitting prompt");
    assert!(
        app.world_mut()
            .query::<&TuiAnimationActive>()
            .single(app.world())
            .unwrap()
            .0,
        "expected MatrixRain animation active while starting"
    );

    app.world_mut()
        .write_message(ServiceInbound(ServiceMessage::AcpSessionCreated {
            sid: sid.clone(),
            acp_session_id: "acp-live-42".to_string(),
        }));
    app.world_mut()
        .write_message(ServiceInbound(ServiceMessage::AcpSessionConfigState {
            sid: sid.clone(),
            configs: vec![
                AcpSessionConfig {
                    config_id: Some("model".to_string()),
                    name: "Model".to_string(),
                    description: None,
                    category: Some("model".to_string()),
                    current_value: "claude-sonnet".to_string(),
                    values: vec![
                        AcpSessionConfigValue {
                            value: "claude-sonnet".to_string(),
                            name: "Sonnet".to_string(),
                            description: None,
                            group: None,
                        },
                        AcpSessionConfigValue {
                            value: "claude-opus".to_string(),
                            name: "Opus".to_string(),
                            description: None,
                            group: None,
                        },
                    ],
                },
                AcpSessionConfig {
                    config_id: Some("mode".to_string()),
                    name: "Mode".to_string(),
                    description: None,
                    category: Some("mode".to_string()),
                    current_value: "ask".to_string(),
                    values: vec![
                        AcpSessionConfigValue {
                            value: "ask".to_string(),
                            name: "Ask".to_string(),
                            description: None,
                            group: None,
                        },
                        AcpSessionConfigValue {
                            value: "plan".to_string(),
                            name: "Plan".to_string(),
                            description: None,
                            group: None,
                        },
                    ],
                },
            ],
        }));
    for _ in 0..3 {
        app.update();
    }

    let after_created = drain_requests(&mut app);
    assert!(
        after_created.iter().any(|msg| matches!(
            msg,
            ClientMessage::Shared(SharedMessage::AgentInput { sid: actual, text, .. })
                if actual == &sid && text == "fix the failing test"
        )),
        "expected queued AgentInput flush after AcpSessionCreated: {after_created:?}"
    );

    app.world_mut()
        .write_message(ServiceInbound(ServiceMessage::Shared(
            SharedEvent::AgentDelta {
                sid: sid.clone(),
                text: "Checking the test failure now.".to_string(),
            },
        )));
    for _ in 0..3 {
        app.update();
    }
    let streaming_frame = frame_text(&mut app);
    assert!(
        streaming_frame.contains("Checking the test failure now."),
        "expected streamed delta in transcript:\n{streaming_frame}"
    );

    app.world_mut()
        .write_message(ServiceInbound(ServiceMessage::Shared(
            SharedEvent::AgentAwaitingApproval {
                sid: sid.clone(),
                call_id: "call-7".to_string(),
                name: "run_shell".to_string(),
                args: JsonValue::String("cargo test".to_string()),
            },
        )));
    for _ in 0..3 {
        app.update();
    }
    let approval_frame = frame_text(&mut app);
    assert!(
        approval_frame.contains("run_shell"),
        "expected approval modal showing tool name:\n{approval_frame}"
    );

    press_key(&mut app, TuiKeyEvent::from(TuiKeyCode::Char('y')));
    let approval_requests = drain_requests(&mut app);
    assert!(
        approval_requests.iter().any(|msg| matches!(
            msg,
            ClientMessage::Shared(SharedMessage::AgentApprove {
                sid: actual,
                call_id,
                decision: ApprovalDecision::Allow,
            }) if actual == &sid && call_id == "call-7"
        )),
        "expected AgentApprove(Allow), got: {approval_requests:?}"
    );

    press_key(
        &mut app,
        TuiKeyEvent::from((
            TuiKeyCode::Char('c'),
            TuiKeyModifiers {
                ctrl: true,
                ..TuiKeyModifiers::default()
            },
        )),
    );
    let cancel_requests = drain_requests(&mut app);
    assert!(
        cancel_requests.iter().any(|msg| matches!(
            msg,
            ClientMessage::Shared(SharedMessage::AgentCancel { sid: actual }) if actual == &sid
        )),
        "expected Ctrl+C while streaming to send AgentCancel: {cancel_requests:?}"
    );
    assert!(
        app.should_exit().is_none(),
        "Ctrl+C while streaming must cancel turn rather than exit"
    );

    app.world_mut()
        .write_message(ServiceInbound(ServiceMessage::Shared(
            SharedEvent::AgentMessagesSnapshot {
                sid: sid.clone(),
                messages: vec![
                    Message::user("fix the failing test"),
                    Message::Assistant {
                        blocks: vec![
                            AssistantBlock::ToolUse {
                                call_id: "call-7".to_string(),
                                name: "run_shell".to_string(),
                                args: "cargo test".to_string(),
                                kind: None,
                                parent_call_id: None,
                            },
                            AssistantBlock::Text("All tests are green now.".to_string()),
                        ],
                    },
                ],
            },
        )));
    app.world_mut()
        .write_message(ServiceInbound(ServiceMessage::Shared(
            SharedEvent::AgentRunStatusChanged {
                sid: sid.clone(),
                status: AgentRunStatus::Idle,
            },
        )));
    for _ in 0..3 {
        app.update();
    }
    let settled_frame = frame_text(&mut app);
    assert!(
        settled_frame.contains("All tests are green now."),
        "expected final assistant message:\n{settled_frame}"
    );

    press_key(&mut app, TuiKeyEvent::from(TuiKeyCode::BackTab));
    let mode_requests = drain_requests(&mut app);
    assert!(
        mode_requests.iter().any(|msg| matches!(
            msg,
            ClientMessage::AcpSetSessionConfig { sid: actual, value, .. }
                if actual == &sid && value == "plan"
        )),
        "expected Shift+Tab to cycle mode to plan: {mode_requests:?}"
    );

    let exit = press_key(
        &mut app,
        TuiKeyEvent::from((
            TuiKeyCode::Char('c'),
            TuiKeyModifiers {
                ctrl: true,
                ..TuiKeyModifiers::default()
            },
        )),
    );
    assert_eq!(exit, Some(AppExit::Success));
    let exit_requests = drain_requests(&mut app);
    assert!(
        exit_requests.iter().any(
            |msg| matches!(msg, ClientMessage::DetachAgentSession { sid: actual } if actual == &sid)
        ),
        "expected DetachAgentSession on clean exit: {exit_requests:?}"
    );
}

#[test]
fn start_tui_slash_commands_resume_and_approval_deny() {
    let workspace = vmux_test::TempDir::new("vmux-tui-start").unwrap();
    let (mut app, _page) = spawn_start_app(workspace.path());
    let _ = drain_requests(&mut app);

    type_text(&mut app, "/res");
    app.update();
    let slash_frame = frame_text(&mut app);
    assert!(
        slash_frame.contains("/resume"),
        "expected slash popover with /resume:\n{slash_frame}"
    );
    press_key(&mut app, TuiKeyEvent::from(TuiKeyCode::Esc));

    type_text(&mut app, "/resume acp-old-99");
    press_key(&mut app, TuiKeyEvent::from(TuiKeyCode::Enter));
    let resume_requests = drain_requests(&mut app);
    let sid = resume_requests
        .iter()
        .find_map(|msg| match msg {
            ClientMessage::SpawnAcpAgent {
                sid,
                resume_acp_session_id: Some(resume_id),
                ..
            } if resume_id == "acp-old-99" => Some(sid.clone()),
            _ => None,
        })
        .expect("expected SpawnAcpAgent with resume_acp_session_id");

    app.world_mut()
        .write_message(ServiceInbound(ServiceMessage::Shared(
            SharedEvent::AgentAwaitingApproval {
                sid: sid.clone(),
                call_id: "call-deny".to_string(),
                name: "delete_file".to_string(),
                args: JsonValue::String("README.md".to_string()),
            },
        )));
    for _ in 0..3 {
        app.update();
    }
    press_key(&mut app, TuiKeyEvent::from(TuiKeyCode::Char('n')));
    let deny_requests = drain_requests(&mut app);
    assert!(
        deny_requests.iter().any(|msg| matches!(
            msg,
            ClientMessage::Shared(SharedMessage::AgentApprove {
                sid: actual,
                call_id,
                decision: ApprovalDecision::Deny,
            }) if actual == &sid && call_id == "call-deny"
        )),
        "expected AgentApprove(Deny), got: {deny_requests:?}"
    );

    type_text(&mut app, "/exit");
    let exit = press_key(&mut app, TuiKeyEvent::from(TuiKeyCode::Enter));
    assert_eq!(exit, Some(AppExit::Success));
}

#[test]
fn start_tui_respawns_fresh_agent_session_after_spawn_error() {
    let workspace = vmux_test::TempDir::new("vmux-tui-start").unwrap();
    let (mut app, _page) = spawn_start_app(workspace.path());
    let _ = drain_requests(&mut app);

    type_text(&mut app, "first attempt");
    press_key(&mut app, TuiKeyEvent::from(TuiKeyCode::Enter));
    let first_requests = drain_requests(&mut app);
    let first_sid = first_requests
        .iter()
        .find_map(|msg| match msg {
            ClientMessage::SpawnAcpAgent { sid, .. } => Some(sid.clone()),
            _ => None,
        })
        .expect("expected first SpawnAcpAgent");

    app.world_mut()
        .write_message(ServiceInbound(ServiceMessage::Error {
            message: "spawn failed".to_string(),
        }));
    for _ in 0..3 {
        app.update();
    }

    type_text(&mut app, "second attempt");
    press_key(&mut app, TuiKeyEvent::from(TuiKeyCode::Enter));
    let retry_requests = drain_requests(&mut app);
    let second_sid = retry_requests
        .iter()
        .find_map(|msg| match msg {
            ClientMessage::SpawnAcpAgent {
                sid,
                resume_acp_session_id,
                ..
            } => {
                assert_eq!(*resume_acp_session_id, None);
                Some(sid.clone())
            }
            _ => None,
        })
        .expect("expected fresh SpawnAcpAgent after startup error");
    assert_ne!(second_sid, first_sid);

    app.world_mut()
        .write_message(ServiceInbound(ServiceMessage::AcpSessionCreated {
            sid: second_sid.clone(),
            acp_session_id: "acp-fresh-2".to_string(),
        }));
    for _ in 0..3 {
        app.update();
    }
    let flushed = drain_requests(&mut app);
    let sent_prompts: Vec<&str> = flushed
        .iter()
        .filter_map(|msg| match msg {
            ClientMessage::Shared(SharedMessage::AgentInput { sid, text, .. })
                if sid == &second_sid =>
            {
                Some(text.as_str())
            }
            _ => None,
        })
        .collect();
    assert_eq!(sent_prompts, vec!["second attempt"]);
}
