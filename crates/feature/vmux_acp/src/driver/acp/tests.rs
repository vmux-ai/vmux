use agent_client_protocol::schema::v1::{
    ContentBlock, ContentChunk, Implementation, McpCapabilities, McpServer, PermissionOption,
    PermissionOptionKind, PromptCapabilities, ReadTextFileRequest, RequestPermissionRequest,
    SessionConfigOption, SessionConfigOptionCategory, SessionConfigSelectGroup,
    SessionConfigSelectOption, SessionId, SessionMode, SessionModeState, SessionUpdate, TerminalId,
    TextContent, ToolCall, ToolCallUpdateFields, ToolKind,
};
use bevy_app::{App, TaskPoolPlugin};
use bevy_ecs::prelude::{Entity, Name};
use bevy_ecs::system::RunSystemOnce;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use tokio::sync::{broadcast, mpsc, oneshot};
use vmux_api::protocol::{
    AgentAttachment, AgentPromptEnvelope, AgentRunStatus, ApprovalDecision, ManagedMcpDisclosure,
    ManagedMcpServer, ManagedMcpTransport, ServiceMessage, SharedEvent,
};
use vmux_api::session::{AssistantBlock, Message};
use vmux_ecs::ProcessId;
use vmux_process::{ProcessPlugin, ProcessRuntime};

use super::prompt::prompt_content_blocks;
use super::protocol::{
    AcpAgentInfo, AcpFileContents, AcpFsScope, AcpPermissionOptions, AcpStderrTail,
    PromptCompletion, SafeVmuxCli,
};
use super::session::{ensure_session, load_requested_session};
use super::terminal::{
    AcpTerminalExit, create_terminal, release_terminal, terminal_output, wait_for_terminal_exit,
};
use super::*;
use crate::acp::projection::AcpTranscripts;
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
    harness.shared.fail_startup("thread_active_writer".into());
    harness.shared.report_startup_exit();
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
        let (processes, _process_runtime) = ProcessRuntime::new(wake.clone());
        let (projection, projection_inboxes) =
            AcpProjectionSenders::open_with_waker(crate::acp::AcpWake::waker(wake));
        let shared = Arc::new(AcpShared::with_projection(
            "s1".into(),
            PathBuf::from("/tmp"),
            ProcessId::new(),
            stream_tx,
            processes,
            projection,
        ));
        let mut app = App::new();
        app.add_plugins(crate::acp::AcpRuntimePlugin);
        let entity = app
            .world_mut()
            .spawn((
                vmux_session::SessionId("s1".into()),
                crate::acp::AcpSessionShared(Arc::clone(&shared)),
                crate::acp::AcpSessionCwd(PathBuf::from("/tmp")),
                crate::acp::projection::AcpProjectionOrder::default(),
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
            .run_system_once(move |transcripts: AcpTranscripts| transcripts.messages(entity))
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
            SafeVmuxCli::allows(tool, args),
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
    ] {
        assert!(
            !SafeVmuxCli::allows(tool, args),
            "should reject {tool} {args}"
        );
    }
}
