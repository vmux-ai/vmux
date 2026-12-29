use std::path::Path;
use vmux_git::worktree;

use crate::settings::SpaceConfig;
use bevy_ecs::message::MessageCursor;
use vmux_api::protocol::{AgentNotify, AgentPayload, AgentRequest, ServiceMessage};
use vmux_contract::agent::{AgentCommandResponse, AgentRequestReady};
use vmux_contract::layout::tab::{Tab, TabWorkspace, TabWorktree};
use vmux_contract::session::{Session, SessionId};
use vmux_ecs::{Cwd, EntityTarget};
use vmux_git::worktree::ManagedWorktreeRoot;
use vmux_test::{TestCorePlugins, TestTempDir};
use vmux_transport::ServiceConnected;

use super::*;

struct WorkspaceFixture {
    app: App,
    root: TestTempDir,
    repository: TestTempDir,
    anchor: ProcessId,
    tab: Entity,
    session: Entity,
    service: MessageCursor<ServiceRequest>,
    ready: MessageCursor<AgentRequestReady>,
    responses: MessageCursor<AgentCommandResponse>,
}

#[cfg(test)]
impl WorkspaceFixture {
    fn new() -> Self {
        let repository = TestTempDir::new("vmux-space-agent-repo").unwrap();
        let root = TestTempDir::new("vmux-space-agent-root").unwrap();
        for args in [
            vec!["init", "--quiet", "-b", "main"],
            vec![
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.com",
                "commit",
                "--allow-empty",
                "--no-gpg-sign",
                "--quiet",
                "--message",
                "initial",
            ],
        ] {
            assert!(
                std::process::Command::new("git")
                    .current_dir(repository.path())
                    .args(args)
                    .status()
                    .unwrap()
                    .success()
            );
        }
        let project = repository.path().canonicalize().unwrap();
        let mut app = App::new();
        app.add_plugins((
            (
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                TestCorePlugins,
                worktree::JobsPlugin,
            ),
            vmux_contract::agent::AgentRequestDispatchPlugin,
            worktree::CheckoutPlugin,
            AgentWorkspaceRequestPlugin,
        ));
        app.world_mut().spawn(SpaceConfig::default());
        app.world_mut().spawn((
            Name::new("Managed worktree root"),
            ManagedWorktreeRoot(root.path().into()),
        ));
        let anchor = ProcessId::default();
        let tab = app
            .world_mut()
            .spawn((
                Tab {
                    name: "Task".into(),
                    startup_dir: Some(project.to_string_lossy().into_owned()),
                },
                TabWorkspace {
                    project_dir: project.to_string_lossy().into_owned(),
                },
            ))
            .id();
        let pane = app.world_mut().spawn(ChildOf(tab)).id();
        let session = app
            .world_mut()
            .spawn((Session, SessionId("routing-session".into()), Cwd(project)))
            .id();
        let stack = app
            .world_mut()
            .spawn((EntityTarget::<Session>::new(session), ChildOf(pane)))
            .id();
        app.world_mut().spawn((anchor, ChildOf(stack)));
        Self {
            app,
            root,
            repository,
            anchor,
            tab,
            session,
            service: Default::default(),
            ready: Default::default(),
            responses: Default::default(),
        }
    }

    fn named(&mut self, branch: &str) -> AgentRequestId {
        let request_id = AgentRequestId::new();
        self.app.world_mut().write_message(AgentRequestInput {
            request_id,
            origin: CommandOrigin::Agent {
                sid: Some("routing-session".into()),
                anchor: None,
            },
            request: AgentRequest::try_from(AgentPayload(&AgentCreateWorktreeOnBranch {
                anchor: self.anchor,
                branch: branch.into(),
                project: None,
            }))
            .unwrap(),
        });
        request_id
    }

    fn following(&mut self) -> AgentRequestId {
        let request_id = AgentRequestId::new();
        self.app.world_mut().write_message(AgentRequestInput {
            request_id,
            origin: CommandOrigin::Agent {
                sid: Some("routing-session".into()),
                anchor: None,
            },
            request: AgentRequest::try_from(AgentPayload(&AgentNotify {
                title: Some("following".into()),
                body: None,
            }))
            .unwrap(),
        });
        request_id
    }

    fn wait_for_rebind(&mut self) -> (AgentRequestId, String, String) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            self.app.update();
            for request in self
                .service
                .read(self.app.world().resource::<Messages<ServiceRequest>>())
            {
                if let ClientMessage::RebindAcpWorkspaceWithReply {
                    request_id,
                    sid,
                    cwd,
                } = &request.0
                {
                    return (*request_id, sid.clone(), cwd.clone());
                }
            }
            assert!(
                std::time::Instant::now() < deadline,
                "native rebind was not requested"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    }
}

#[test]
fn checkout_commit_and_acp_rebind_precede_reply_and_following_command_delivery() {
    let mut fixture = WorkspaceFixture::new();
    let setup = fixture.named("feature/test");
    let following = fixture.following();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut rebind = false;
    let mut replied = false;
    loop {
        fixture.app.update();
        let requests: Vec<_> = fixture
            .service
            .read(fixture.app.world().resource::<Messages<ServiceRequest>>())
            .map(|request| request.0.clone())
            .collect();
        for request in requests {
            match request {
                ClientMessage::RebindAcpWorkspaceWithReply {
                    request_id,
                    sid,
                    cwd,
                } => {
                    assert_eq!(sid, "routing-session");
                    assert_eq!(
                        fixture.app.world().get::<Cwd>(fixture.session).unwrap().0,
                        fixture.repository.path().canonicalize().unwrap()
                    );
                    for _ in 0..8 {
                        fixture.app.update();
                    }
                    assert!(
                        !fixture
                            .ready
                            .read(
                                fixture
                                    .app
                                    .world()
                                    .resource::<Messages<AgentRequestReady>>()
                            )
                            .any(|request| request.request_id == following)
                    );
                    assert!(
                        fixture
                            .app
                            .world()
                            .get::<TabWorktree>(fixture.tab)
                            .is_none()
                    );
                    fixture.app.world_mut().write_message(ServiceInbound(
                        ServiceMessage::AcpWorkspaceRebindResult {
                            request_id,
                            sid,
                            cwd,
                            error: None,
                        },
                    ));
                    rebind = true;
                }
                ClientMessage::AgentCommandResponse { request_id, result }
                    if request_id == setup =>
                {
                    assert!(rebind);
                    assert!(matches!(result, AgentCommandResult::Text(_)));
                    replied = true;
                }
                _ => {}
            }
        }
        let delivered = fixture
            .ready
            .read(
                fixture
                    .app
                    .world()
                    .resource::<Messages<AgentRequestReady>>(),
            )
            .any(|request| request.request_id == following);
        if delivered {
            assert!(replied);
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "workspace batch did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let directory = fixture
        .app
        .world()
        .get::<Cwd>(fixture.session)
        .unwrap()
        .0
        .clone();
    assert!(directory.starts_with(fixture.root.path().canonicalize().unwrap()));
    assert_eq!(
        fixture
            .app
            .world()
            .get::<TabWorktree>(fixture.tab)
            .unwrap()
            .branch,
        "feature/test"
    );
    assert_ne!(directory, fixture.repository.path().canonicalize().unwrap());
}

#[test]
fn failed_native_rebind_does_not_activate_the_tab_or_release_following_commands() {
    let mut fixture = WorkspaceFixture::new();
    let setup = fixture.named("feature/rebind-failure");
    let following = fixture.following();
    let (request_id, sid, cwd) = fixture.wait_for_rebind();
    fixture.app.world_mut().write_message(ServiceInbound(
        ServiceMessage::AcpWorkspaceRebindResult {
            request_id,
            sid,
            cwd: cwd.clone(),
            error: Some("controlled native refusal".into()),
        },
    ));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut replied = false;
    loop {
        fixture.app.update();
        assert!(
            !fixture
                .ready
                .read(
                    fixture
                        .app
                        .world()
                        .resource::<Messages<AgentRequestReady>>()
                )
                .any(|request| request.request_id == following)
        );
        for request in fixture
            .service
            .read(fixture.app.world().resource::<Messages<ServiceRequest>>())
        {
            if let ClientMessage::AgentCommandResponse { request_id, result } = &request.0
                && *request_id == setup
            {
                assert!(matches!(result, AgentCommandResult::Error(_)));
                replied = true;
            }
        }
        if let Some(response) = fixture
            .responses
            .read(
                fixture
                    .app
                    .world()
                    .resource::<Messages<AgentCommandResponse>>(),
            )
            .find(|response| response.request_id == following)
        {
            assert!(replied);
            assert!(matches!(response.result, AgentCommandResult::Error(_)));
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "failed rebind did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(
        fixture.app.world().get::<Cwd>(fixture.session).unwrap().0,
        fixture.repository.path().canonicalize().unwrap()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<TabWorktree>(fixture.tab)
            .is_none()
    );
    assert!(!Path::new(&cwd).exists());
}

#[test]
fn reconnecting_resends_the_correlated_rebind_and_releases_the_workspace_gate() {
    let mut fixture = WorkspaceFixture::new();
    let connection = fixture.app.world_mut().spawn(ServiceConnected).id();
    let setup = fixture.named("feature/reconnected-rebind");
    let following = fixture.following();
    let initial = fixture.wait_for_rebind();
    fixture
        .app
        .world_mut()
        .entity_mut(connection)
        .remove::<ServiceConnected>();
    for _ in 0..4 {
        fixture.app.update();
        assert!(Path::new(&initial.2).exists());
        assert!(
            !fixture
                .ready
                .read(
                    fixture
                        .app
                        .world()
                        .resource::<Messages<AgentRequestReady>>()
                )
                .any(|request| request.request_id == following)
        );
    }
    fixture
        .app
        .world_mut()
        .entity_mut(connection)
        .insert(ServiceConnected);
    let replayed = fixture.wait_for_rebind();
    assert_eq!(replayed, initial);
    for _ in 0..4 {
        fixture.app.update();
        assert!(
            fixture
                .service
                .read(fixture.app.world().resource::<Messages<ServiceRequest>>())
                .all(|request| !matches!(
                    request.0,
                    ClientMessage::RebindAcpWorkspaceWithReply { .. }
                ))
        );
    }
    fixture.app.world_mut().write_message(ServiceInbound(
        ServiceMessage::AcpWorkspaceRebindResult {
            request_id: replayed.0,
            sid: replayed.1,
            cwd: replayed.2.clone(),
            error: None,
        },
    ));
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut replied = false;
    loop {
        fixture.app.update();
        for request in fixture
            .service
            .read(fixture.app.world().resource::<Messages<ServiceRequest>>())
        {
            if let ClientMessage::AgentCommandResponse { request_id, result } = &request.0
                && *request_id == setup
            {
                assert!(matches!(result, AgentCommandResult::Text(_)));
                replied = true;
            }
        }
        if fixture
            .ready
            .read(
                fixture
                    .app
                    .world()
                    .resource::<Messages<AgentRequestReady>>(),
            )
            .any(|request| request.request_id == following)
        {
            assert!(replied);
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "reconnected workspace did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(
        fixture.app.world().get::<Cwd>(fixture.session).unwrap().0,
        PathBuf::from(replayed.2)
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<TabWorktree>(fixture.tab)
            .unwrap()
            .branch,
        "feature/reconnected-rebind"
    );
}

#[test]
fn removing_the_tab_during_rebind_drains_native_rollback_before_checkout_cleanup() {
    for rollback_fails in [false, true] {
        let mut fixture = WorkspaceFixture::new();
        let connection = fixture.app.world_mut().spawn(ServiceConnected).id();
        let setup = fixture.named("feature/retired-owner");
        let following = fixture.following();
        let (request_id, sid, cwd) = fixture.wait_for_rebind();
        fixture.app.world_mut().despawn(fixture.tab);
        for _ in 0..20 {
            fixture.app.update();
            assert!(Path::new(&cwd).exists());
        }
        fixture.app.world_mut().write_message(ServiceInbound(
            ServiceMessage::AcpWorkspaceRebindResult {
                request_id,
                sid,
                cwd: cwd.clone(),
                error: None,
            },
        ));
        let (request_id, sid, restored) = fixture.wait_for_rebind();
        assert_eq!(
            PathBuf::from(&restored),
            fixture.repository.path().canonicalize().unwrap()
        );
        for _ in 0..20 {
            fixture.app.update();
            assert!(Path::new(&cwd).exists());
            assert!(
                !fixture
                    .ready
                    .read(
                        fixture
                            .app
                            .world()
                            .resource::<Messages<AgentRequestReady>>()
                    )
                    .any(|request| request.request_id == following)
            );
        }
        fixture
            .app
            .world_mut()
            .entity_mut(connection)
            .remove::<ServiceConnected>();
        for _ in 0..4 {
            fixture.app.update();
            assert!(Path::new(&cwd).exists());
        }
        fixture
            .app
            .world_mut()
            .entity_mut(connection)
            .insert(ServiceConnected);
        let replayed = fixture.wait_for_rebind();
        assert_eq!(replayed, (request_id, sid.clone(), restored.clone()));
        let error = rollback_fails.then(|| "controlled rollback refusal".to_string());
        fixture.app.world_mut().write_message(ServiceInbound(
            ServiceMessage::AcpWorkspaceRebindResult {
                request_id,
                sid,
                cwd: restored,
                error,
            },
        ));
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        loop {
            fixture.app.update();
            if fixture
                .service
                .read(fixture.app.world().resource::<Messages<ServiceRequest>>())
                .any(|request| {
                    matches!(
                        &request.0,
                        ClientMessage::AgentCommandResponse {
                            request_id,
                            result: AgentCommandResult::Error(_),
                        } if *request_id == setup
                    )
                })
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "retired rebind did not finish"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(Path::new(&cwd).exists(), rollback_fails);
        let expected = if rollback_fails {
            PathBuf::from(&cwd)
        } else {
            fixture.repository.path().canonicalize().unwrap()
        };
        assert_eq!(
            fixture.app.world().get::<Cwd>(fixture.session).unwrap().0,
            expected
        );
    }
}

#[test]
fn failure_of_a_same_session_workspace_group_retires_its_inactive_sibling_gate() {
    let mut fixture = WorkspaceFixture::new();
    let original = fixture.anchor;
    let stack = {
        let world = fixture.app.world_mut();
        let mut actors = world.query::<(&ProcessId, &ChildOf)>();
        actors
            .iter(world)
            .find(|(id, _)| **id == original)
            .unwrap()
            .1
            .parent()
    };
    let sibling = ProcessId::default();
    fixture.app.world_mut().spawn((sibling, ChildOf(stack)));
    fixture.named("invalid branch");
    fixture.anchor = sibling;
    let second = fixture.named("feature/queued");
    fixture.anchor = original;
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    loop {
        fixture.app.update();
        if fixture
            .responses
            .read(
                fixture
                    .app
                    .world()
                    .resource::<Messages<AgentCommandResponse>>(),
            )
            .any(|response| {
                response.request_id == second
                    && matches!(response.result, AgentCommandResult::Error(_))
            })
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "sibling request did not fail"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    let retry = fixture.named("another invalid branch");
    loop {
        fixture.app.update();
        if fixture
            .service
            .read(fixture.app.world().resource::<Messages<ServiceRequest>>())
            .any(|request| {
                matches!(
                    &request.0,
                    ClientMessage::AgentCommandResponse {
                        request_id,
                        result: AgentCommandResult::Error(_),
                    } if *request_id == retry
                )
            })
        {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "inactive gate blocked a new workspace request"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn failed_workspace_prerequisite_denies_following_commands() {
    let mut fixture = WorkspaceFixture::new();
    let setup = fixture.named("invalid branch");
    let following = fixture.following();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    let mut replied = false;
    loop {
        fixture.app.update();
        assert!(
            !fixture
                .ready
                .read(
                    fixture
                        .app
                        .world()
                        .resource::<Messages<AgentRequestReady>>()
                )
                .any(|request| request.request_id == following)
        );
        for request in fixture
            .service
            .read(fixture.app.world().resource::<Messages<ServiceRequest>>())
        {
            if let ClientMessage::AgentCommandResponse { request_id, result } = &request.0
                && *request_id == setup
            {
                assert!(matches!(result, AgentCommandResult::Error(_)));
                replied = true;
            }
        }
        if let Some(response) = fixture
            .responses
            .read(
                fixture
                    .app
                    .world()
                    .resource::<Messages<AgentCommandResponse>>(),
            )
            .find(|response| response.request_id == following)
        {
            assert!(replied);
            assert!(matches!(response.result, AgentCommandResult::Error(_)));
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "failed workspace batch did not finish"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(
        fixture.app.world().get::<Cwd>(fixture.session).unwrap().0,
        fixture.repository.path().canonicalize().unwrap()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<TabWorktree>(fixture.tab)
            .is_none()
    );
}

#[test]
fn failed_checkout_without_message_releases_agent_gate() {
    let mut fixture = WorkspaceFixture::new();
    let setup = fixture.named("release-gate-branch");
    let checkout = loop {
        fixture.app.update();
        if let Some(waiting) = fixture
            .app
            .world_mut()
            .query::<&WaitingCheckout>()
            .iter(fixture.app.world())
            .next()
        {
            break waiting.checkout;
        }
    };
    fixture
        .app
        .world_mut()
        .entity_mut(checkout)
        .insert(vmux_ecs::OperationState::Failed);
    fixture.app.update();
    fixture.app.update();

    let replied_error = fixture
        .service
        .read(fixture.app.world().resource::<Messages<ServiceRequest>>())
        .any(|request| {
            matches!(
                &request.0,
                ClientMessage::AgentCommandResponse {
                    request_id,
                    result: AgentCommandResult::Error(_),
                } if *request_id == setup
            )
        });
    assert!(replied_error);
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&AgentRequestGate>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}
