use super::*;
use bevy_app::prelude::App;
use bevy_ecs::prelude::Name;
use vmux_contract::event::InstallPhase;
use vmux_contract::session::{AgentId, RunState, Session, SessionId};
use vmux_ecs::Cwd;
use vmux_profile::{ActiveProfile, Paths, Profile, ProfileDirectories};
use vmux_test::{Driver, TempDir};
use vmux_transport::ServiceConnected;

#[test]
fn catalog_command_rejects_package_runners() {
    for command in ["npx", "/usr/local/bin/uvx"] {
        let config = AcpAgentConfig {
            id: "test".into(),
            name: "Test".into(),
            command: command.into(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: None,
            version: None,
        };
        assert!(AcpLaunch::configured_catalog(&config, "").is_err());
    }
    let config = AcpAgentConfig {
        id: "test".into(),
        name: "Test".into(),
        command: "/usr/local/bin/custom-acp".into(),
        args: Vec::new(),
        env: Vec::new(),
        cwd: None,
        version: None,
    };
    assert!(AcpLaunch::configured_catalog(&config, "").is_ok());
}

struct InstallFixture {
    app: App,
}

impl InstallFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            vmux_job::JobsPlugin,
            vmux_tool::io::ObservationIoPlugin,
            vmux_os::installer::activation::PackageActivationPlugin,
            install::InstallPlugin,
        ))
        .add_message::<ServiceRequest>()
        .add_message::<vmux_contract::agent::SwapStackSession>();
        app.world_mut().spawn((
            Name::new("Test"),
            ActiveProfile(Profile::named("test")),
            ProfileDirectories(Paths::current()),
        ));
        Self { app }
    }

    fn wake(&mut self) -> std::sync::Arc<RetirementWake> {
        let wake = std::sync::Arc::new(RetirementWake(std::sync::atomic::AtomicBool::new(false)));
        self.app
            .insert_resource(vmux_ecs::JobWake(std::task::Waker::from(wake.clone())));
        wake
    }
}

impl AcpInstallJob {
    fn completed(message: &str) -> Self {
        Self {
            package: None,
            task: None,
            outcome: Some(AcpInstallOutcome {
                launch: Err(message.to_string()),
            }),
        }
    }
}

impl AcpInstallKey {
    fn fixture(agent_id: &str) -> Self {
        Self::from(&PendingAcpInstall {
            profile: None,
            agents: PathBuf::new(),
            catalog: None,
            catalog_revision: 0,
            selected_agent: None,
            agent_id: agent_id.to_string(),
            fallback: None,
            shell: String::new(),
        })
    }
}

struct TestSession;

impl TestSession {
    fn bundle(agent_id: &str, sid: &str) -> impl Bundle {
        (
            Session,
            SessionId(sid.to_string()),
            AgentId(agent_id.to_string()),
            Cwd(PathBuf::from("/workspace")),
            ProcessAnchor(vmux_ecs::ProcessId::default()),
        )
    }
}

struct RetirementWake(std::sync::atomic::AtomicBool);

impl std::task::Wake for RetirementWake {
    fn wake(self: std::sync::Arc<Self>) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
    fn wake_by_ref(self: &std::sync::Arc<Self>) {
        self.0.store(true, std::sync::atomic::Ordering::Release);
    }
}

#[test]
fn retiring_a_shared_install_wakes_the_pending_replacement() {
    let mut fixture = InstallFixture::new();
    let wake = fixture.wake();
    let app = &mut fixture.app;
    let job = app
        .world_mut()
        .spawn((
            AcpInstallKey::fixture("agent"),
            InstallState::preparing(),
            AcpInstallJob::completed("canceled"),
            Retiring,
        ))
        .id();
    let session = app
        .world_mut()
        .spawn((
            TestSession::bundle("agent", "next"),
            RunState::Idle,
            PendingAcpInstall {
                profile: None,
                agents: PathBuf::new(),
                catalog: None,
                catalog_revision: 0,
                selected_agent: None,
                agent_id: "agent".into(),
                fallback: None,
                shell: String::new(),
            },
        ))
        .id();
    app.update();
    assert!(app.world().get_entity(job).is_err());
    assert!(app.world().get::<PendingAcpInstall>(session).is_some());
    assert!(app.world().get::<AcpLaunchStarted>(session).is_none());
    assert!(wake.0.load(std::sync::atomic::Ordering::Acquire));
}

#[test]
fn completed_install_progress_describes_agent_startup() {
    let progress = InstallState::from_phase(InstallPhase::Done, Some(100), "ready");
    assert_eq!(progress.pct, None);
    assert_eq!(progress.message, "Starting agent…");

    let progress = InstallState::from_phase(InstallPhase::Downloading, Some(42), "downloading");
    assert_eq!(progress.pct, Some(42));
    assert_eq!(progress.message, "downloading");
}

#[test]
fn install_job_tracks_waiting_sessions_through_relationship() {
    let mut app = App::new();
    let job = app.world_mut().spawn_empty().id();
    let stack = app
        .world_mut()
        .spawn(AcpInstallWaiter {
            job,
            sid: "session".to_string(),
            agent_id: "agent".to_string(),
        })
        .id();

    let waiters = app.world().get::<AcpInstallWaiters>(job).unwrap();
    assert_eq!(waiters.iter().collect::<Vec<_>>(), vec![stack]);
}

#[test]
fn replaced_acp_session_ignores_stale_install_outcome() {
    let mut fixture = InstallFixture::new();
    let app = &mut fixture.app;
    let job = app
        .world_mut()
        .spawn((
            AcpInstallKey::fixture("claude"),
            InstallState::preparing(),
            AcpInstallJob::completed("stale failure"),
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            TestSession::bundle("codex", "new-session"),
            AcpLaunchStarted,
            AcpInstallWaiter {
                job,
                sid: "old-session".to_string(),
                agent_id: "claude".to_string(),
            },
            RunState::Idle,
        ))
        .id();

    app.update();

    assert!(app.world().get::<AcpInstallWaiter>(stack).is_none());
    assert!(app.world().get::<AcpLaunchStarted>(stack).is_none());
    assert!(matches!(
        app.world().get::<RunState>(stack),
        Some(RunState::Idle)
    ));
    assert!(app.world().get_entity(job).is_err());
}

#[test]
fn removing_process_anchor_clears_install_waiter() {
    let mut fixture = InstallFixture::new();
    let app = &mut fixture.app;
    let job = app
        .world_mut()
        .spawn((
            AcpInstallKey::fixture("claude"),
            InstallState::preparing(),
            AcpInstallJob::completed("stale failure"),
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            TestSession::bundle("claude", "old-session"),
            AcpLaunchStarted,
            AcpInstallWaiter {
                job,
                sid: "old-session".to_string(),
                agent_id: "claude".to_string(),
            },
            RunState::Idle,
        ))
        .id();

    app.world_mut().entity_mut(stack).remove::<ProcessAnchor>();
    app.update();

    assert!(app.world().get::<AcpInstallWaiter>(stack).is_none());
    assert!(app.world().get::<AcpLaunchStarted>(stack).is_none());
    assert!(matches!(
        app.world().get::<RunState>(stack),
        Some(RunState::Idle)
    ));
    assert!(app.world().get_entity(job).is_err());
}

#[test]
fn deliver_injects_resolved_profile_and_project_mcp_servers_into_spawn_request() {
    fn resolve_fixture_mcp(
        requests: Query<(Entity, &vmux_tool::PendingMcpResolve)>,
        mut commands: Commands,
    ) {
        for (entity, request) in &requests {
            assert!(request.cwd.is_some());
            commands
                .entity(entity)
                .remove::<vmux_tool::PendingMcpResolve>()
                .insert(vmux_tool::McpResolveOutcome {
                    managed: vec![vmux_api::protocol::ManagedMcpServer {
                        name: "profile-http".into(),
                        transport: vmux_api::protocol::ManagedMcpTransport::Http,
                        url: Some("https://mcp.example.com/mcp".into()),
                        ..Default::default()
                    }],
                    diagnostics: Vec::new(),
                    repo_root: None,
                });
        }
    }

    let dir = TempDir::new("vmux-acp-install").unwrap();
    let paths = Paths::at(Profile::named("test"), dir.join("data"));
    let repo = dir.join("repo");
    dir.create_dir("repo/.git").unwrap();

    let mut app = App::new();
    app.init_resource::<vmux_tool::McpRegistryInstalled>()
        .add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            vmux_job::JobsPlugin,
            vmux_tool::io::ObservationIoPlugin,
            vmux_os::installer::activation::PackageActivationPlugin,
            install::InstallPlugin,
        ))
        .add_systems(Update, resolve_fixture_mcp)
        .add_message::<ServiceRequest>()
        .add_message::<vmux_contract::agent::SwapStackSession>();
    app.world_mut().spawn((
        Name::new("Test"),
        ActiveProfile(Profile::named("test")),
        ProfileDirectories(paths),
    ));
    app.world_mut().spawn(ServiceConnected);
    let job = app
        .world_mut()
        .spawn((
            AcpInstallKey::fixture("claude-acp"),
            InstallState::preparing(),
            AcpInstallJob {
                package: None,
                task: None,
                outcome: Some(AcpInstallOutcome {
                    launch: Ok(AcpLaunch {
                        command: "/bin/claude-acp".into(),
                        args: Vec::new(),
                        env: Vec::new(),
                    }),
                }),
            },
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            Session,
            SessionId("s-mcp".into()),
            AgentId("claude-acp".into()),
            Cwd(repo),
            ProcessAnchor(vmux_ecs::ProcessId::default()),
            AcpLaunchStarted,
            AcpInstallWaiter {
                job,
                sid: "s-mcp".into(),
                agent_id: "claude-acp".into(),
            },
            RunState::Idle,
        ))
        .id();

    Driver(&mut app)
        .drive_until(std::time::Duration::from_secs(5), |world| {
            world
                .get_resource::<Messages<ServiceRequest>>()
                .is_some_and(|messages| !messages.is_empty())
        })
        .expect("ACP deliver did not emit SpawnAcpAgent after MCP resolution");
    let request = Driver(&mut app)
        .drain_messages::<ServiceRequest>()
        .pop()
        .unwrap();
    let vmux_api::protocol::ClientMessage::SpawnAcpAgentWithMcp(spawn) = request.0 else {
        panic!("expected SpawnAcpAgentWithMcp");
    };
    assert!(
        !spawn.mcp_args.iter().any(|arg| arg == "mcp"),
        "ACP sessions must not inject built-in vmux MCP by default"
    );
    assert!(
        spawn
            .env
            .iter()
            .any(|(key, value)| key == "VMUX_ANCHOR" && value == &spawn.anchor.to_string())
    );
    assert!(
        spawn
            .env
            .iter()
            .any(|(key, value)| key == "VMUX_PROFILE" && !value.is_empty())
    );
    let managed_mcp_servers = spawn.managed_mcp_servers;
    assert!(
        managed_mcp_servers
            .iter()
            .any(|server| server.name == "profile-http")
    );
    assert!(
        !managed_mcp_servers
            .iter()
            .any(|server| server.name == "disabled-here")
    );
    assert!(
        !managed_mcp_servers
            .iter()
            .any(|server| server.name == "untrusted-project")
    );
    assert!(app.world().get::<AcpSpawnQueued>(stack).is_some());
    assert!(
        app.world()
            .get::<vmux_tool::McpResolveOutcome>(stack)
            .is_none()
    );
}
