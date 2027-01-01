use std::collections::VecDeque;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::Duration;
use vmux_api::protocol::AgentPromptComposition;

use agent_client_protocol::schema::v1::{
    ContentBlock, ContentChunk, Implementation, McpCapabilities, McpServer, PermissionOption,
    PermissionOptionKind, PromptCapabilities, ReadTextFileRequest, RequestPermissionRequest,
    SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelectGroup,
    SessionConfigSelectOption, SessionId, SessionMode, SessionModeState, SessionUpdate, TerminalId,
    TextContent, ToolCall, ToolCallUpdateFields, ToolKind,
};
use bevy_app::{App, TaskPoolPlugin};
use bevy_ecs::prelude::{ChildOf, Entity, Name, Query, With};
use bevy_ecs::system::RunSystemOnce;
use tokio::process::Command;
use tokio::sync::{broadcast, mpsc, oneshot};
use tokio::time;
use vmux_api::json::JsonValue;
use vmux_api::protocol::{
    AgentAttachment, AgentPromptEnvelope, AgentRunStatus, ApprovalDecision, ManagedMcpDisclosure,
    ManagedMcpServer, ManagedMcpTransport, ServiceMessage, SharedEvent,
};
use vmux_api::session::{AssistantBlock, Message};
use vmux_contract::session::SessionId as ContractSessionId;
use vmux_ecs::{Order, ProcessId};
use vmux_process::{ProcessPlugin, Runtime};

use super::policy::ToolApprovalPolicy;
use super::prompt::PromptDispatch;
use super::protocol::{
    AcpAgentInfo, AcpFileContents, AcpFsScope, AcpPermissionOptions, AcpStderrTail,
    PromptCompletion,
};
use super::shared::{PromptBegin, PromptFinish, StartupExit, StartupFailure};
use super::terminal::{AcpTerminalExit, TerminalCleanupGuard};
use super::*;
use crate::acp::projection::{AcpMessage, AcpProjectionOrder, AcpTranscriptEntry, AcpTranscripts};
use crate::acp::workspace::WorkspaceLocation;

mod session;
mod terminal;

struct ProjectionHarness {
    app: App,
    entity: Entity,
    shared: Arc<AcpShared>,
    stream: broadcast::Receiver<ServiceMessage>,
}

#[test]
fn startup_exit_preserves_the_specific_resume_failure() {
    let mut harness = ProjectionHarness::new(4);
    let () = StartupFailure(
        &harness.shared.startup,
        &harness.shared.projection,
        "thread_active_writer".into(),
    )
    .into();
    let () = StartupExit(&harness.shared.startup, &harness.shared.projection).into();
    harness.app.update();
    assert!(
        matches!(harness.stream.try_recv(), Ok(ServiceMessage::Shared(SharedEvent::AgentRunStatusChanged { status: AgentRunStatus::Errored(error), .. })) if error == "thread_active_writer")
    );
    assert!(harness.stream.try_recv().is_err());
}

impl ProjectionHarness {
    fn new(capacity: usize) -> Self {
        let (stream_tx, stream) = broadcast::channel(capacity);
        let (wake, _) = mpsc::unbounded_channel();
        let _process_runtime = vmux_process::RuntimeBundle::from(wake.clone());
        let processes = _process_runtime.handle.0.clone();
        let (projection, projection_inboxes) =
            AcpProjectionSenders::open_with_waker(Waker::from(crate::acp::AcpWake(wake)));
        let shared = Arc::new(AcpShared::from((
            "s1".into(),
            PathBuf::from("/tmp"),
            ProcessId::default(),
            stream_tx,
            processes,
            projection,
        )));
        let mut app = App::new();
        app.add_plugins(crate::acp::AcpRuntimePlugin);
        let entity = app
            .world_mut()
            .spawn((
                ContractSessionId("s1".into()),
                crate::acp::AcpSessionShared(Arc::clone(&shared)),
                crate::acp::AcpSessionCwd(PathBuf::from("/tmp")),
                AcpProjectionOrder::default(),
                projection_inboxes,
                crate::acp::AcpAgentName::default(),
                crate::acp::AcpSessionConfigs::default(),
                crate::acp::AcpRunState(AgentRunStatus::Idle),
                crate::acp::AcpApprovalState::default(),
                crate::acp::AcpHistoryReplay::default(),
            ))
            .id();
        Self {
            app,
            entity,
            shared,
            stream,
        }
    }

    fn update(&mut self) {
        self.app.update();
    }

    fn messages(&mut self) -> Vec<Message> {
        let entity = self.entity;
        self.app
            .world_mut()
            .run_system_once(
                move |transcripts: Query<
                    (&ChildOf, &Order, &AcpMessage),
                    With<AcpTranscriptEntry>,
                >| { Vec::from(AcpTranscripts(&transcripts, entity)) },
            )
            .unwrap()
    }

    fn approval_details(&mut self, query: ApprovalDetailsQuery) -> Option<(String, String)> {
        let (response, mut receiver) = oneshot::channel();
        self.shared.projection.approval_details(query, response);
        self.update();
        receiver.try_recv().unwrap()
    }
}

#[test]
fn safe_vmux_cli_allows_single_read_and_ui_commands() {
    for (tool, args) in [
        ("Bash", r#"{"command":"vmux ask --prompt 'pick one'"}"#),
        ("shell", r#"{"command":"vmux --json project select /repo"}"#),
        (
            "run_shell_command",
            r#"{"command":"vmux --profile work knowledge search \"ecs policy\""}"#,
        ),
        (
            "execute_command",
            r#"{"cmd":["vmux","--anchor","123","browser","snapshot","--json"]}"#,
        ),
        ("terminal", r#"{"command":"vmux layout read"}"#),
        ("exec", r#"{"command":"vmux terminal read --id p1"}"#),
        ("bash", r#"{"command":"vmux space list"}"#),
        ("bash", r#"{"command":"vmux bookmark list"}"#),
        ("bash", r#"{"command":"vmux settings get"}"#),
        ("bash", r#"{"command":"vmux vault status"}"#),
        ("bash", r#"{"command":"vmux ui list"}"#),
        ("bash", r#"{"command":"vmux mcp list"}"#),
        ("bash", r#"{"command":"vmux mcp describe foo"}"#),
    ] {
        assert!(
            ToolApprovalPolicy {
                tool_name: tool,
                args_json: args,
            }
            .is_safe_vmux_cli(),
            "should allow {tool} {args}"
        );
    }
}

#[test]
fn safe_vmux_cli_rejects_chaining_subshells_mutations_and_spoofed_paths() {
    for (tool, args) in [
        ("Bash", r#"{"command":"vmux space list && rm -rf /"}"#),
        ("Bash", r#"{"command":"vmux space list; echo hi"}"#),
        ("Bash", r#"{"command":"vmux space list | cat"}"#),
        ("Bash", r#"{"command":"vmux ask $(whoami)"}"#),
        ("Bash", r#"{"command":"vmux ask `whoami`"}"#),
        ("Bash", r#"{"command":"vmux space list > /tmp/out"}"#),
        ("Bash", "{\"command\":\"vmux space list\\nrm -rf /\"}"),
        ("Bash", r#"{"command":"vmux ask 'unclosed"}"#),
        ("Bash", r#"{"command":"vmux terminal run cargo test"}"#),
        ("Bash", r#"{"command":"vmux knowledge write foo"}"#),
        ("Bash", r#"{"command":"vmux settings set theme dark"}"#),
        ("Bash", r#"{"command":"/tmp/evil/vmux space list"}"#),
        ("Bash", r#"{"command":"ls -la"}"#),
        ("Read", r#"{"command":"vmux space list"}"#),
        ("Bash", r#"{"command":"vmux --profile"}"#),
        (
            "Bash",
            r#"{"command":"vmux space list --inspect-snapshot /tmp/pwn"}"#,
        ),
        (
            "Bash",
            r#"{"command":"vmux space list --inspect-snapshot=/tmp/pwn"}"#,
        ),
        (
            "Bash",
            r#"{"command":"vmux browser snapshot --out /tmp/pwn"}"#,
        ),
        (
            "Bash",
            r#"{"command":"vmux browser snapshot --out=/tmp/pwn"}"#,
        ),
        ("Bash", r#"{"command":"vmux browser snapshot -o /tmp/pwn"}"#),
    ] {
        assert!(
            !ToolApprovalPolicy {
                tool_name: tool,
                args_json: args,
            }
            .is_safe_vmux_cli(),
            "should reject {tool} {args}"
        );
    }
}

#[test]
fn sandbox_classify_exit_ignores_zero_exit_code() {
    assert_eq!(
        sandbox::SandboxFailure::try_from((Some(0), "sandbox-exec: benign stdout")).ok(),
        None
    );
    assert!(matches!(
        sandbox::SandboxFailure::try_from((Some(1), "sandbox-exec: profile error")).ok(),
        Some(sandbox::SandboxFailure::ApplyFailed(_))
    ));
}

#[test]
fn prompt_completion_cancel_wins() {
    assert_eq!(
        AgentRunStatus::from(PromptCompletion {
            cancelled: false,
            error: None,
        }),
        AgentRunStatus::Idle
    );
    assert_eq!(
        AgentRunStatus::from(PromptCompletion {
            cancelled: false,
            error: Some("boom".into()),
        }),
        AgentRunStatus::Errored("boom".into())
    );
    assert_eq!(
        AgentRunStatus::from(PromptCompletion {
            cancelled: true,
            error: Some("boom".into()),
        }),
        AgentRunStatus::Interrupted
    );
}

#[test]
fn private_context_wraps_wire_prompt_without_changing_display_text() {
    let wire = String::from(AgentPromptComposition(
        "continue here",
        Some("prior conversation"),
    ));

    assert!(bool::from(AgentPromptEnvelope(&wire)));
    assert!(wire.contains("prior conversation"));
    assert!(wire.ends_with("continue here"));
    assert_eq!(String::from(AgentPromptComposition("plain", None)), "plain");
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
        scope.resolve(Path::new("/work/a.rs")),
        Some(PathBuf::from("/work/a.rs"))
    );
    assert!(scope.resolve(Path::new("/etc/passwd")).is_none());
    assert!(scope.resolve(Path::new("/work/../etc/passwd")).is_none());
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
    let gen1 = u64::from(PromptBegin(
        &harness.shared.prompt,
        &harness.shared.projection,
    ));
    harness.update();
    let gen2 = u64::from(PromptBegin(
        &harness.shared.prompt,
        &harness.shared.projection,
    ));
    harness.update();
    assert_eq!(gen1 + 1, gen2);

    harness
        .shared
        .projection
        .approval_requested(RemoteApproval {
            call_id: "call-2".into(),
            name: "run".into(),
            args: JsonValue::Object(Vec::new()),
        });
    harness.update();
    while harness.stream.try_recv().is_ok() {}

    harness
        .shared
        .prompt
        .cancel_requested
        .store(true, Ordering::SeqCst);

    assert!(!bool::from(PromptFinish(
        &harness.shared.prompt,
        &harness.shared.projection,
        gen1,
        Some("stale error".into()),
    )));
    harness.update();

    assert!(
        harness
            .shared
            .prompt
            .cancel_requested
            .load(Ordering::SeqCst)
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

    assert!(bool::from(PromptFinish(
        &harness.shared.prompt,
        &harness.shared.projection,
        gen2,
        None,
    )));
    harness.update();

    assert!(
        !harness
            .shared
            .prompt
            .cancel_requested
            .load(Ordering::SeqCst)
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

#[tokio::test]
async fn ensure_session_creates_once_then_reuses_id() {
    let calls = AtomicUsize::new(0);
    let mut session_id = None;
    let (created_id, created) = PromptDispatch::ensure_session(&mut session_id, || {
        calls.fetch_add(1, Ordering::SeqCst);
        async { Ok::<SessionId, ()>(SessionId::new("created")) }
    })
    .await
    .unwrap();
    assert!(created);
    assert_eq!(created_id.to_string(), "created");

    let (reused_id, created) = PromptDispatch::ensure_session(&mut session_id, || {
        calls.fetch_add(1, Ordering::SeqCst);
        async { Ok::<SessionId, ()>(SessionId::new("unexpected")) }
    })
    .await
    .unwrap();
    assert!(!created);
    assert_eq!(reused_id.to_string(), "created");
    assert_eq!(calls.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn failed_session_creation_remains_retryable() {
    let mut session_id = None;
    let result = PromptDispatch::ensure_session(&mut session_id, || async {
        Err::<SessionId, &'static str>("create failed")
    })
    .await;
    assert_eq!(result.unwrap_err(), "create failed");
    assert!(session_id.is_none());
}

#[tokio::test]
async fn cancelling_an_unanswered_initialize_drains_without_publishing_a_session() {
    let directory = tempfile::tempdir().unwrap();
    let marker = directory.path().join("initialized");
    let script = directory.path().join("agent.py");
    fs::write(&script, "import json,os,sys\nrequest=json.loads(sys.stdin.readline())\nassert request['method']=='initialize'\nopen(os.environ['TEST_INIT_FILE'],'w').write('ready')\nfor line in sys.stdin: pass\n").unwrap();
    let (stream, mut events) = broadcast::channel(8);
    let (wake, _) = mpsc::unbounded_channel();
    let _process_runtime = vmux_process::RuntimeBundle::from(wake);
    let processes = _process_runtime.handle.0.clone();
    let (projection, _receiver, _wake) = AcpProjectionSenders::open_test();
    let shared = Arc::new(AcpShared::from((
        "cancel-initialize".into(),
        directory.path().to_path_buf(),
        ProcessId::default(),
        stream,
        processes,
        projection,
    )));
    let (_prompt_tx, prompts) = mpsc::unbounded_channel();
    let (_approval_tx, approvals) = mpsc::unbounded_channel();
    let (_config_tx, configs) = mpsc::unbounded_channel();
    let (_auth_tx, auths) = mpsc::unbounded_channel();
    let (_cancel_tx, cancels) = mpsc::unbounded_channel();
    let (close_tx, closes) = mpsc::unbounded_channel();
    let mut launch = Command::new("python3");
    launch
        .arg(&script)
        .env("TEST_INIT_FILE", &marker)
        .current_dir(directory.path())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let transport = AcpTransport {
        launch,
        profile: None,
        mcp_servers: AcpMcpServers::default(),
        resume: None,
        shared,
        inputs: AcpTransportInputs {
            prompts,
            approvals,
            configs,
            auths,
            cancels,
            closes,
        },
    };
    let run = tokio::spawn(transport.into_future());
    time::timeout(Duration::from_secs(5), async {
        while !marker.exists() {
            time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    close_tx.send(()).unwrap();
    time::timeout(Duration::from_secs(2), run)
        .await
        .unwrap()
        .unwrap();
    while let Ok(event) = events.try_recv() {
        assert!(!matches!(event, ServiceMessage::AcpSessionCreated { .. }));
    }
}
