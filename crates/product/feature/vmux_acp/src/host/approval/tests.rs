use super::*;
use crate::approval::{Binding, File};
use serde_json::json;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};
use vmux_ecs::Active;
use vmux_test::{TestDriver, TestTempDir};

struct Fixture {
    app: App,
    directory: TestTempDir,
    path: PathBuf,
    file: Entity,
    next: u64,
}

impl Fixture {
    fn new(content: Option<&str>) -> Self {
        let directory = TestTempDir::new("vmux-acp-approval").unwrap();
        let path = directory.join("approvals.ron");
        if let Some(content) = content {
            directory.write_file("approvals.ron", content).unwrap();
        }
        let mut value = Self {
            app: App::new(),
            directory,
            path,
            file: Entity::PLACEHOLDER,
            next: 0,
        };
        value.install();
        let file_entity = value.file;
        TestDriver(&mut value.app)
            .drive_until(Duration::from_secs(8), |world| {
                let file = world.get::<File>(file_entity).unwrap();
                file.loaded || file.read_failed
            })
            .expect("approval production workflow did not settle");
        value
    }

    fn install(&mut self) {
        self.app = App::new();
        self.app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            super::ApprovalPlugin,
        ));
        self.app
            .world_mut()
            .write_message(StoreRequested(self.path.clone()));
        self.app.update();
        self.file = self
            .app
            .world_mut()
            .query_filtered::<Entity, (With<File>, With<Active>)>()
            .single(self.app.world())
            .unwrap();
    }

    fn wait(&mut self, mut ready: impl FnMut(&mut Self) -> bool) {
        let deadline = Instant::now() + Duration::from_secs(8);
        loop {
            self.app.update();
            if ready(self) {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "approval production workflow did not settle"
            );
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    fn session(&mut self, agent: &str, cwd: &Path, call: &str, tool: &str) -> Entity {
        self.next += 1;
        let session = self
            .app
            .world_mut()
            .spawn((
                Session,
                SessionId(format!("s{}", self.next)),
                AgentId(agent.into()),
                Cwd(cwd.into()),
                RunState::AwaitingApproval,
                vmux_contract::session::RunApproval {
                    call_id: call.into(),
                    name: tool.into(),
                    args: json!({}),
                },
            ))
            .id();
        self.app.update();
        session
    }

    fn reply(&mut self, session: Entity, call: &str, decision: ApprovalDecision) {
        self.app.world_mut().trigger(AgentApprovalReply {
            session,
            call_id: call.into(),
            decision,
        });
        self.app.update();
    }

    fn requests(&mut self) -> Vec<ServiceRequest> {
        self.app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .collect()
    }

    fn saved(&mut self, agent: &str, tool: &str) -> bool {
        let Ok(bytes) = std::fs::read(&self.path) else {
            return false;
        };
        let Ok(codec) = crate::approval::codec::Codec::try_from(bytes.as_slice()) else {
            return false;
        };
        let records = Vec::from(codec);
        records
            .iter()
            .any(|(stored_agent, _, stored_tool)| stored_agent == agent && stored_tool == tool)
    }
}

#[test]
fn stale_call_cannot_send_a_reply_or_remember_a_grant() {
    let mut fixture = Fixture::new(None);
    let directory = fixture.directory.path().to_path_buf();
    let session = fixture.session("one", &directory, "current", "edit");
    fixture.reply(session, "stale", ApprovalDecision::AllowAlways);
    assert!(fixture.requests().is_empty());
    assert_eq!(
        fixture.app.world().get::<RunState>(session),
        Some(&RunState::AwaitingApproval)
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_contract::session::RunApproval>(session)
            .map(|approval| approval.call_id.as_str()),
        Some("current")
    );
    assert!(!fixture.path.exists());
}

#[test]
fn one_time_and_denied_decisions_preserve_wire_scope_and_do_not_persist() {
    for decision in [ApprovalDecision::Allow, ApprovalDecision::Deny] {
        let mut fixture = Fixture::new(None);
        let directory = fixture.directory.path().to_path_buf();
        let session = fixture.session("one", &directory, "call", "edit");
        fixture.reply(session, "call", decision);
        let requests = fixture.requests();
        assert!(
            matches!(requests.as_slice(), [ServiceRequest(ClientMessage::Shared(SharedMessage::AgentApprove { sid, call_id, decision: actual }))] if sid == "s1" && call_id == "call" && *actual == decision)
        );
        fixture.reply(session, "call", decision);
        assert!(fixture.requests().is_empty());
        assert!(!fixture.path.exists());
    }
}

#[test]
fn persisted_grant_automatically_answers_only_the_matching_agent_and_call_once() {
    let mut fixture = Fixture::new(None);
    let directory = fixture.directory.path().to_path_buf();
    vmux_git::worktree::CheckoutInfo::initialize(&directory).unwrap();
    let session = fixture.session("codex-acp", &directory, "first", "mcp__vmux__run");
    fixture.reply(session, "first", ApprovalDecision::AllowAlways);
    fixture.wait(|fixture| fixture.saved("codex-acp", "mcp_vmux_run"));
    fixture.install();
    fixture.wait(|fixture| {
        fixture
            .app
            .world()
            .get::<File>(fixture.file)
            .unwrap()
            .loaded
    });
    let session = fixture.session("codex-acp", &directory, "next", "mcp.vmux.run");
    fixture.wait(|fixture| {
        matches!(
            fixture.app.world().get::<RunState>(session),
            Some(RunState::Streaming)
        )
    });
    let requests = fixture.requests();
    assert!(
        matches!(requests.as_slice(), [ServiceRequest(ClientMessage::Shared(SharedMessage::AgentApprove { call_id, decision: ApprovalDecision::AllowAlways, .. }))] if call_id == "next")
    );
    fixture.app.update();
    assert!(fixture.requests().is_empty());
    let alias = fixture.session("codex", &directory, "alias", "mcp.vmux.run");
    fixture.wait(|fixture| fixture.app.world().get::<Binding>(alias).is_some());
    assert!(fixture.requests().is_empty());
    assert!(matches!(
        fixture.app.world().get::<RunState>(alias),
        Some(RunState::AwaitingApproval)
    ));
}

#[test]
fn failed_initial_read_preserves_the_file_and_retry_merges_other_agents() {
    let mut fixture = Fixture::new(Some("{"));
    let directory = fixture.directory.path().to_path_buf();
    let session = fixture.session("one", &directory, "first", "edit");
    fixture.reply(session, "first", ApprovalDecision::AllowAlways);
    fixture.wait(|fixture| {
        fixture
            .app
            .world()
            .get::<File>(fixture.file)
            .unwrap()
            .read_failed
    });
    assert_eq!(std::fs::read_to_string(&fixture.path).unwrap(), "{");
    let namespace = std::fs::canonicalize(&directory)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let repaired = Vec::try_from(crate::approval::codec::Codec::from(vec![(
        "other",
        namespace.as_str(),
        "other_tool",
    )]))
    .unwrap();
    std::fs::write(&fixture.path, &repaired).unwrap();
    fixture.app.world_mut().entity_mut(session).insert((
        RunState::AwaitingApproval,
        vmux_contract::session::RunApproval {
            call_id: "retry".into(),
            name: "edit".into(),
            args: json!({}),
        },
    ));
    fixture.reply(session, "retry", ApprovalDecision::AllowAlways);
    fixture.wait(|fixture| fixture.saved("one", "edit"));
    let stored = Vec::from(
        crate::approval::codec::Codec::try_from(std::fs::read(&fixture.path).unwrap().as_slice())
            .unwrap(),
    );
    assert!(stored.iter().any(|(agent, _, _)| agent == "one"));
    assert!(stored.iter().any(|(agent, scope, tool)| agent == "other"
        && scope == &namespace
        && tool == "other_tool"));
}

#[test]
fn quitting_before_scope_and_initial_read_completion_saves_accepted_permission() {
    let mut fixture = Fixture::new(None);
    let directory = fixture.directory.path().to_path_buf();
    let session = fixture.session("one", &directory, "first", "edit");
    fixture.app.world_mut().trigger(AgentApprovalReply {
        session,
        call_id: "first".into(),
        decision: ApprovalDecision::AllowAlways,
    });
    fixture.app.world_mut().write_message(AppExit::Success);
    fixture.app.update();
    assert!(fixture.saved("one", "edit"));
}

#[test]
fn quitting_after_a_pending_older_write_keeps_the_newest_grant() {
    let mut fixture = Fixture::new(None);
    let directory = fixture.directory.path().to_path_buf();
    let session = fixture.session("one", &directory, "first", "edit");
    fixture.reply(session, "first", ApprovalDecision::AllowAlways);
    fixture.wait(|fixture| {
        fixture
            .app
            .world()
            .get::<File>(fixture.file)
            .unwrap()
            .write
            .is_some()
            || fixture.saved("one", "edit")
    });
    fixture.app.world_mut().entity_mut(session).insert((
        RunState::AwaitingApproval,
        vmux_contract::session::RunApproval {
            call_id: "second".into(),
            name: "run".into(),
            args: json!({}),
        },
    ));
    fixture.app.world_mut().trigger(AgentApprovalReply {
        session,
        call_id: "second".into(),
        decision: ApprovalDecision::AllowAlways,
    });
    fixture.app.world_mut().write_message(AppExit::Success);
    fixture.app.update();
    assert!(fixture.saved("one", "edit"));
    assert!(fixture.saved("one", "run"));
}

#[test]
fn noncanonical_legacy_keys_do_not_broaden_authorization_during_loading() {
    let mut fixture = Fixture::new(None);
    let directory = fixture.directory.path().to_path_buf();
    let namespace = std::fs::canonicalize(&directory)
        .unwrap()
        .to_string_lossy()
        .into_owned();
    let input = Vec::try_from(crate::approval::codec::Codec::from(vec![
        ("ONE", namespace.as_str(), "edit"),
        ("one", namespace.as_str(), "mcp.vmux.run"),
    ]))
    .unwrap();
    std::fs::write(&fixture.path, input).unwrap();
    fixture.install();
    fixture.wait(|fixture| {
        fixture
            .app
            .world()
            .get::<File>(fixture.file)
            .unwrap()
            .loaded
    });
    let session = fixture.session("one", &directory, "current", "mcp__vmux__run");
    fixture.wait(|fixture| fixture.app.world().get::<Binding>(session).is_some());
    assert!(fixture.requests().is_empty());
    assert!(matches!(
        fixture.app.world().get::<RunState>(session),
        Some(RunState::AwaitingApproval)
    ));
}
