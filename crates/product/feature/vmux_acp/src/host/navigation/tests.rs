use std::path::PathBuf;

use crate::{AcpAgentConfig, AgentSettings};
use bevy_ecs::system::RunSystemOnce;
use bevy_time::Time;
use vmux_ecs::UiEvent;
use vmux_test::{TestDriver, TestTempDir};

use super::transition::{BeginInlineTransition, CaptureTransitionSnapshot, TransitionTarget};
use super::*;
use crate::host::acp::registry::{Distribution, RegistryAgent};
use crate::host::page_opener::{AgentPageOpenWorkspace, RetryRequested};

fn registry_agent(id: &str, name: &str, icon: Option<&str>) -> RegistryAgent {
    RegistryAgent {
        id: id.to_string(),
        name: name.to_string(),
        version: None,
        description: None,
        icon: icon.map(str::to_string),
        distribution: Distribution::default(),
    }
}

#[test]
fn catalog_reads_agent_icons_from_entities() {
    let mut world = World::new();
    world.spawn(registry_agent(
        "mistral-vibe",
        "Mistral Vibe",
        Some("https://cdn.example/vibe.svg"),
    ));
    world.spawn(registry_agent(
        "claude-acp",
        "Claude Agent",
        Some("https://cdn.example/claude.svg"),
    ));

    let icons = world
        .run_system_once(|catalog: AcpCatalog| {
            (
                catalog.icon("mistral-vibe"),
                catalog.icon("claude-acp"),
                catalog.icon("absent"),
            )
        })
        .unwrap();

    assert_eq!(icons.0.as_deref(), Some("https://cdn.example/vibe.svg"));
    assert_eq!(icons.1.as_deref(), Some("https://cdn.example/claude.svg"));
    assert_eq!(icons.2, None);
}

#[test]
fn catalog_prefers_registry_name_then_config_then_id() {
    let mut world = World::new();
    world.spawn(registry_agent("claude-acp", "Claude", None));

    let names = world
        .run_system_once(|catalog: AcpCatalog| {
            let mut config = AcpAgentConfig {
                id: "claude-acp".into(),
                name: "Configured Claude".into(),
                command: "npx".into(),
                args: vec![],
                env: vec![],
                cwd: None,
                version: None,
            };
            let registry = catalog.profile_name(&config.id, Some(&config));
            let configured = catalog.profile_name("configured", Some(&config));
            config.name = "   ".into();
            let fallback = catalog.profile_name("fallback", Some(&config));
            (registry, configured, fallback)
        })
        .unwrap();

    assert_eq!(names.0, "Claude");
    assert_eq!(names.1, "Configured Claude");
    assert_eq!(names.2, "fallback");
}

#[test]
fn agent_swap_retains_the_previous_surface_until_attachment_handoff() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<SwapStackSession>()
        .add_systems(Update, swap);
    app.world_mut().spawn(AgentSettings::default());
    app.world_mut()
        .spawn(registry_agent("claude-acp", "Claude", None));
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("session-1".into()),
            Name::new("Task"),
            Cwd(PathBuf::from("/tmp")),
            AgentId("codex".into()),
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();
    let previous = app
        .world_mut()
        .spawn((vmux_contract::layout::surface::Browser, ChildOf(stack)))
        .id();
    app.world_mut().write_message(SwapStackSession {
        stack,
        target_agent: "claude-acp".into(),
        cwd: PathBuf::new(),
        handoff: None,
    });

    app.update();

    assert!(app.world().get_entity(previous).is_ok());
    assert!(
        app.world()
            .get::<vmux_contract::PageNavigation>(stack)
            .is_some()
    );
    assert_eq!(
        app.world_mut()
            .query_filtered::<(), With<super::super::attachment::PendingAcpAgentAttachment>>()
            .iter(app.world())
            .count(),
        1
    );
}

#[test]
fn manager_target_preserves_requested_agent() {
    let url = Route::manager_for_agent(AgentId("codex".into()));
    let target = TransitionTarget(&Route::parse(&url).unwrap(), &url).metadata();

    assert_eq!(target.url, url);
}

#[test]
fn stale_inline_transition_restores_the_previous_view() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::UiStatePlugin::<ChatUiState>::default(),
        vmux_ecs::UiStatePlugin::<SessionDetailUiState>::default(),
    ))
    .add_systems(Update, discard_stale_inline_transitions);
    let stale = vmux_ecs::PageOpenId::new();
    let current = vmux_ecs::PageOpenId::new();
    let original = PageMetadata {
        url: Route::Manager.url(),
        title: "Sessions".into(),
        ..Default::default()
    };
    let view = app
        .world_mut()
        .spawn((
            PageMetadata {
                url: Route::Session(SessionId("stale".into())).url(),
                title: "Stale".into(),
                ..Default::default()
            },
            SessionView,
            PreparingAgentChatView,
            UiState::<ChatUiState>::default(),
            UiState::<SessionDetailUiState>::default(),
            InlineTransitionSnapshot {
                metadata: Some(original.clone()),
                session_view: false,
                session_manager_view: true,
                transition_view: true,
                hosts_launcher: false,
                page_ready: true,
                chat_state: None,
                detail_state: None,
            },
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            vmux_contract::PageNavigation(current),
            StartInlineTransition {
                webview: view,
                navigation: Some(stale),
            },
        ))
        .id();

    app.update();

    assert!(app.world().get::<StartInlineTransition>(stack).is_none());
    assert_eq!(app.world().get::<PageMetadata>(view), Some(&original));
    assert!(app.world().get::<SessionManagerView>(view).is_some());
    assert!(app.world().get::<SessionView>(view).is_none());
    assert!(app.world().get::<StartInlineTransitionView>(view).is_some());
    assert!(app.world().get::<vmux_ecs::page::PageReady>(view).is_some());
    assert!(app.world().get::<UiState<ChatUiState>>(view).is_none());
    assert!(
        app.world()
            .get::<UiState<SessionDetailUiState>>(view)
            .is_none()
    );
    assert!(app.world().get::<InlineTransitionSnapshot>(view).is_none());
}

#[test]
fn workspace_check_runs_once_before_releasing_page_open() {
    let repository = TestTempDir::new("vmux-acp-nav-repo").unwrap();
    vmux_git::worktree::CheckoutInfo::initialize(repository.path()).unwrap();
    let path = repository.path().to_string_lossy().into_owned();
    let mut app = App::new();
    app.init_resource::<vmux_git::GitRuntime>().add_systems(
        Update,
        (poll_workspace_checks, start_workspace_checks).chain(),
    );
    let tab = app
        .world_mut()
        .spawn((
            Tab {
                startup_dir: Some(path.clone()),
                ..Default::default()
            },
            TabWorkspace {
                project_dir: path.clone(),
            },
        ))
        .id();
    let request = app
        .world_mut()
        .spawn((
            PageOpenDeferred,
            PendingWorkspaceCheck {
                tab,
                project_dir: path.clone(),
                startup_dir: Some(path),
            },
        ))
        .id();

    TestDriver(&mut app)
        .drive_until(std::time::Duration::from_secs(2), |world| {
            world.get::<PageOpenDeferred>(request).is_none()
        })
        .expect("workspace check should release PageOpenDeferred");

    assert!(app.world().get::<TabDirDecided>(tab).is_some());
    assert!(
        app.world()
            .get::<vmux_contract::space::RepositoryNeedsWorktree>(tab)
            .is_some()
    );
    assert!(app.world().get::<PendingWorkspaceCheck>(request).is_none());
    assert!(app.world().get::<WorkspaceCheckTask>(request).is_none());
}

#[test]
fn opening_session_rebinds_the_ancestor_tab_workspace() {
    let mut world = World::new();
    world.spawn(AgentSettings::default());
    world.insert_resource(Time::<()>::default());
    world.spawn(vmux_contract::space::SpaceWorkspaces::default());
    let tab = world
        .spawn((
            Tab {
                startup_dir: Some("/old".into()),
                ..Default::default()
            },
            TabWorkspace {
                project_dir: "/old".into(),
            },
        ))
        .id();
    let stack = world.spawn(ChildOf(tab)).id();

    world
        .run_system_once(
            move |mut workspace: AgentPageOpenWorkspace, mut commands: Commands| {
                workspace.bind(stack, Path::new("/project"), &mut commands);
            },
        )
        .unwrap();

    assert_eq!(
        world.get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some("/project")
    );
    assert_eq!(
        world.get::<TabWorkspace>(tab).unwrap().project_dir,
        "/project"
    );
}

#[test]
fn runtime_cleanup_removes_every_transient_component() {
    let mut world = World::new();
    let session = world
        .spawn((
            AcpSessionId("acp-session".into()),
            vmux_ecs::ProcessAnchor(vmux_ecs::ProcessId::new()),
            crate::host::acp::AcpLaunchStarted,
            vmux_contract::session::RunState::default(),
            vmux_contract::session::AgentTurnMeta::default(),
            PromptQueue::default(),
            crate::host::runtime::AcpSessionConfigState::default(),
            crate::host::toast::ErrorSurfaced,
            ImportedConversation {
                source_agent: "codex".into(),
                source_sid: "source".into(),
                truncated: false,
                first_prompt: None,
            },
            super::super::handoff::PendingHandoff {
                context: String::new(),
                sent: false,
            },
            vmux_contract::agent::AgentSessionRoot,
            vmux_contract::team::Agent { sid: "sid".into() },
            vmux_contract::team::Profile::registry("Codex", "codex"),
        ))
        .id();

    world
        .run_system_once(move |mut commands: Commands| {
            SessionCommands(&mut commands).cleanup(session);
        })
        .unwrap();
    world.flush();

    assert!(world.get::<AcpSessionId>(session).is_none());
    assert!(world.get::<vmux_ecs::ProcessAnchor>(session).is_none());
    assert!(
        world
            .get::<crate::host::acp::AcpLaunchStarted>(session)
            .is_none()
    );
    assert!(
        world
            .get::<vmux_contract::session::RunState>(session)
            .is_none()
    );
    assert!(
        world
            .get::<vmux_contract::session::AgentTurnMeta>(session)
            .is_none()
    );
    assert!(world.get::<PromptQueue>(session).is_none());
    assert!(
        world
            .get::<crate::host::runtime::AcpSessionConfigState>(session)
            .is_none()
    );
    assert!(
        world
            .get::<crate::host::toast::ErrorSurfaced>(session)
            .is_none()
    );
    assert!(world.get::<ImportedConversation>(session).is_none());
    assert!(
        world
            .get::<super::super::handoff::PendingHandoff>(session)
            .is_none()
    );
    assert!(
        world
            .get::<vmux_contract::agent::AgentSessionRoot>(session)
            .is_none()
    );
    assert!(world.get::<vmux_contract::team::Agent>(session).is_none());
    assert!(world.get::<vmux_contract::team::Profile>(session).is_none());
}

#[test]
fn runtime_detach_preserves_queued_prompts() {
    let mut app = App::new();
    app.add_plugins(vmux_session::QueuePlugin);
    let world = app.world_mut();
    let session = world
        .spawn((
            Session,
            vmux_contract::session::RunState::default(),
            vmux_contract::session::AgentTurnMeta::default(),
            PromptQueue::default(),
        ))
        .id();
    world
        .run_system_once(move |mut queues: vmux_contract::session::QueuedPrompts| {
            queues.enqueue(session, "keep me".into(), Vec::new(), false);
        })
        .unwrap();
    world
        .run_system_once(move |mut commands: Commands| {
            SessionCommands(&mut commands).detach(session);
        })
        .unwrap();
    world.flush();

    let prompt = world
        .run_system_once(move |queues: vmux_contract::session::QueuedPromptReads| {
            queues.visible(session)[0].1.to_string()
        })
        .unwrap();
    assert_eq!(prompt, "keep me");
    assert!(
        world
            .get::<vmux_contract::session::RunState>(session)
            .is_none()
    );
    assert!(
        world
            .get::<vmux_contract::session::AgentTurnMeta>(session)
            .is_none()
    );
}

#[test]
fn cleanup_detaches_runtime_and_redirects_open_views() {
    let mut app = App::new();
    app.add_message::<vmux_ecs::PageOpenRequest>()
        .add_observer(cleanup);
    let session = app
        .world_mut()
        .spawn((Session, PromptQueue::default()))
        .id();
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();

    app.world_mut().trigger(Cleanup { entity: session });
    app.world_mut().flush();

    assert!(app.world().get::<PromptQueue>(session).is_none());
    let requests = app
        .world_mut()
        .resource_mut::<Messages<vmux_ecs::PageOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, Route::Manager.url());
    assert!(matches!(
        requests[0].target,
        vmux_ecs::PageOpenTarget::Stack(entity) if entity == stack
    ));
}

#[test]
fn setup_route_does_not_prepare_a_work_conversation() {
    assert_eq!(Route::parse(&Route::Setup.url()), Some(Route::Setup));
}

#[derive(Resource)]
struct CaptureTarget(Entity);

fn capture_transition(target: Res<CaptureTarget>, mut commands: Commands) {
    commands.queue(CaptureTransitionSnapshot { view: target.0 });
}

#[test]
fn inline_capture_preserves_the_original_page_through_repeated_prepare_frames() {
    let mut app = App::new();
    app.add_systems(Update, capture_transition);
    let original = PageMetadata {
        url: Route::Manager.url(),
        title: "Original page".into(),
        ..Default::default()
    };
    let view = app
        .world_mut()
        .spawn((
            original.clone(),
            SessionManagerView,
            UiState::<ChatUiState>::default(),
        ))
        .id();
    app.insert_resource(CaptureTarget(view));
    app.update();
    let snapshot = app.world().get::<InlineTransitionSnapshot>(view).unwrap();
    assert_eq!(snapshot.metadata.as_ref(), Some(&original));
    assert!(snapshot.session_manager_view);
    assert!(!snapshot.session_view);
    assert!(snapshot.chat_state.is_some());
    app.world_mut().get_mut::<PageMetadata>(view).unwrap().title = "Incoming page".into();
    app.update();
    assert_eq!(
        app.world()
            .get::<InlineTransitionSnapshot>(view)
            .unwrap()
            .metadata
            .as_ref(),
        Some(&original)
    );
}

struct SetupRouting {
    app: App,
    stack: Entity,
    spare: Entity,
}

impl SetupRouting {
    fn new(ready: bool) -> Self {
        let mut registration = App::new();
        registration.add_plugins(vmux_session::SessionPlugin);
        registration.world_mut().spawn(AgentSettings::default());
        registration
            .world_mut()
            .spawn(vmux_ecs::page::PrewarmPage::exact(
                "vmux://start",
                "Start",
                2,
            ));
        registration.world_mut().run_schedule(bevy_app::PreStartup);
        registration.world_mut().run_schedule(bevy_app::Startup);
        let pools: Vec<_> = registration
            .world_mut()
            .query::<&vmux_ecs::page::PrewarmPage>()
            .iter(registration.world())
            .cloned()
            .collect();
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_ecs::UiIpcPlugin,
            vmux_session::DomainPlugin,
            vmux_ecs::UiStatePlugin::<ChatUiState>::default(),
            vmux_ecs::UiStatePlugin::<SessionDetailUiState>::default(),
            super::NavigationPlugin,
            super::super::attach::AttachPlugin,
        ))
        .add_message::<SwapStackSession>()
        .add_message::<vmux_ecs::PageOpenRequest>();
        app.world_mut().spawn(AgentSettings::default());
        let setup_url = pools
            .iter()
            .find(|pool| pool.url == Route::Setup.url())
            .expect("setup prewarm pool")
            .url;
        for pool in pools {
            app.world_mut().spawn(pool);
        }
        let host = app.world_mut().spawn_empty().id();
        let shell = app
            .world_mut()
            .spawn((
                vmux_contract::layout::window::VmuxWindow,
                vmux_contract::layout::window::WindowHost(host),
            ))
            .id();
        app.world_mut().spawn((
            vmux_contract::layout::surface::LayoutCef,
            vmux_ecs::page::PageReady {},
            ChildOf(shell),
        ));
        let stack = app.world_mut().spawn(ChildOf(shell)).id();
        let spare = app
            .world_mut()
            .spawn((
                vmux_contract::layout::surface::HostedPageBundle::from((setup_url, "Sessions")),
                vmux_contract::layout::surface::WarmPageSpare { url: setup_url },
                ChildOf(shell),
            ))
            .id();
        if ready {
            app.world_mut()
                .entity_mut(spare)
                .insert(vmux_ecs::page::PageReady {});
        }
        Self { app, stack, spare }
    }

    fn open(&mut self) -> Entity {
        let id = vmux_ecs::PageOpenId::new();
        self.app
            .world_mut()
            .entity_mut(self.stack)
            .insert(vmux_contract::PageNavigation(id));
        let task = self
            .app
            .world_mut()
            .spawn(PageOpenTask {
                id,
                stack: self.stack,
                url: Route::Setup.url(),
                request_id: None,
            })
            .id();
        self.app.update();
        self.app.update();
        task
    }

    fn view(&mut self) -> Entity {
        self.app
            .world_mut()
            .query::<(Entity, &ChildOf, &PageMetadata)>()
            .iter(self.app.world())
            .find(|(_, parent, metadata)| {
                parent.parent() == self.stack && metadata.url == Route::Setup.url()
            })
            .unwrap()
            .0
    }
}

#[test]
fn selecting_an_agent_attaches_the_session_in_the_reused_setup_page() {
    let mut fixture = SetupRouting::new(true);
    fixture.open();
    let view = fixture.view();
    fixture
        .app
        .world_mut()
        .entity_mut(view)
        .insert(vmux_contract::session::surface::SetupView);
    fixture
        .app
        .world_mut()
        .spawn(registry_agent("mistral-vibe", "Mistral Vibe", None));
    let session = fixture
        .app
        .world_mut()
        .spawn((
            Session,
            SessionId("vibe-setup".into()),
            Name::new("New session"),
            Cwd(PathBuf::from("/tmp")),
            AgentId("mistral-vibe".into()),
            vmux_contract::session::SetupPending,
            PromptQueue::default(),
        ))
        .id();
    fixture.app.world_mut().entity_mut(fixture.stack).insert((
        EntityTarget::<Session>::new(session),
        vmux_contract::session::surface::SetupTarget,
    ));
    let task = fixture.open();
    assert!(fixture.app.world().get::<PageOpenHandled>(task).is_some());
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::ProcessAnchor>(session)
            .is_some()
    );
    assert!(matches!(
        fixture
            .app
            .world()
            .get::<vmux_contract::session::RunState>(session),
        Some(vmux_contract::session::RunState::Idle)
    ));
    assert_eq!(fixture.view(), view);
    assert!(fixture.app.world().get::<SessionView>(view).is_some());
    assert_eq!(
        fixture.app.world().get::<PageMetadata>(view).unwrap().url,
        "vmux://start/onboarding/agent"
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<PageMetadata>(view)
            .unwrap()
            .title
            .replace(['\u{2068}', '\u{2069}'], ""),
        "Setup Mistral Vibe"
    );
    assert!(
        fixture
            .app
            .world_mut()
            .run_system_once(
                move |queues: vmux_contract::session::QueuedPrompts| queues.empty(session)
            )
            .unwrap()
    );
}

#[test]
fn setup_opens_a_cold_page_when_its_prewarmed_renderer_is_not_ready() {
    let mut fixture = SetupRouting::new(false);
    let task = fixture.open();
    assert!(fixture.app.world().get::<PageOpenHandled>(task).is_some());
    assert_ne!(fixture.view(), fixture.spare);
}

#[test]
fn retry_reopens_the_same_session_and_preserves_its_resume_identity() {
    for setup in 0..3 {
        let mut app = App::new();
        app.add_plugins(super::NavigationPlugin)
            .add_message::<vmux_ecs::PageOpenRequest>();
        let session = app
            .world_mut()
            .spawn((
                Session,
                SessionId("same-session".into()),
                AcpSessionId("provider-session".into()),
                vmux_ecs::ProcessAnchor(vmux_ecs::ProcessId::new()),
                crate::host::acp::AcpLaunchStarted,
                crate::host::acp::AcpSpawnQueued,
            ))
            .id();
        let stack = app
            .world_mut()
            .spawn(EntityTarget::<Session>::new(session))
            .id();
        let view = app.world_mut().spawn((SessionView, ChildOf(stack))).id();
        if setup == 1 {
            app.world_mut()
                .entity_mut(view)
                .insert(vmux_contract::session::surface::SetupView);
        } else if setup == 2 {
            app.world_mut()
                .entity_mut(stack)
                .insert(vmux_contract::session::surface::SetupTarget);
        }
        app.world_mut().trigger(UiEvent {
            page: view,
            payload: ChatRetrySession,
        });
        app.world_mut().flush();
        assert!(app.world().get::<RetryRequested>(session).is_some());
        assert!(
            app.world()
                .get::<crate::host::acp::AcpSpawnQueued>(session)
                .is_none()
        );
        assert_eq!(
            app.world().get::<AcpSessionId>(session).unwrap().0,
            "provider-session"
        );
        assert!(
            app.world()
                .get::<vmux_ecs::ProcessAnchor>(session)
                .is_some()
        );
        let opens = app
            .world_mut()
            .resource_mut::<Messages<vmux_ecs::PageOpenRequest>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(opens.len(), 1);
        assert_eq!(
            opens[0].url,
            if setup == 0 {
                Route::Session(SessionId("same-session".into())).url()
            } else {
                Route::Setup.url()
            }
        );
        assert!(
            matches!(opens[0].target, vmux_ecs::PageOpenTarget::Stack(parent) if parent == stack)
        );
    }
}

#[test]
fn stale_inline_transition_on_existing_session_view_preserves_page_ready() {
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::UiStatePlugin::<ChatUiState>::default(),
        vmux_ecs::UiStatePlugin::<SessionDetailUiState>::default(),
    ));
    let next_nav = vmux_ecs::PageOpenId::new();
    let stack = app.world_mut().spawn_empty().id();
    let view = app
        .world_mut()
        .spawn((
            SessionView,
            PreparingAgentChatView,
            vmux_ecs::page::PageReady,
            ChildOf(stack),
        ))
        .id();
    let route = Route::Session(SessionId("next-session".into()));
    let task = PageOpenTask {
        id: next_nav,
        stack,
        url: route.url(),
        request_id: None,
    };

    app.world_mut().commands().queue(BeginInlineTransition {
        route,
        url: task.url,
        stack: task.stack,
        navigation: task.id,
        view,
    });
    app.world_mut().flush();

    assert!(app.world().get::<vmux_ecs::page::PageReady>(view).is_some());
    assert!(app.world().get::<SessionView>(view).is_some());
    assert_eq!(
        app.world()
            .get::<StartInlineTransition>(stack)
            .and_then(|t| t.navigation),
        Some(next_nav)
    );
}
