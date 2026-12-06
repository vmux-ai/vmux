use std::path::PathBuf;

use bevy::ecs::system::RunSystemOnce;
use bevy_cef::prelude::UiInput;
use vmux_setting::AcpAgentConfig;

use super::transition::TransitionProjection;
use super::*;
use crate::host::acp::registry::{Distribution, RegistryAgent};
use crate::host::page_opener::{PageOpener, RetryRequested};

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
    app.add_plugins(MinimalPlugins)
        .insert_resource(AppSettings::default())
        .add_message::<SwapStackSession>()
        .add_systems(Update, swap);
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
        .spawn((vmux_layout::Browser, ChildOf(stack)))
        .id();
    app.world_mut().write_message(SwapStackSession {
        stack,
        target_agent: "claude-acp".into(),
        cwd: PathBuf::new(),
        handoff: None,
    });

    app.update();

    assert!(app.world().get_entity(previous).is_ok());
    assert!(app.world().get::<vmux_ecs::PageNavigation>(stack).is_some());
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
    let url = Route::manager_for_agent(&AgentId("codex".into()));
    let target = TransitionProjection::target_metadata(&Route::parse(&url).unwrap(), &url);

    assert_eq!(target.url, url);
}

#[test]
fn stale_inline_transition_restores_the_previous_view() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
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
            vmux_ecs::PageNavigation::new(current),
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
    let repository = tempfile::tempdir().unwrap();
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
            WorkspaceCheckRequest {
                tab,
                project_dir: path.clone(),
                startup_dir: Some(path),
            },
        ))
        .id();

    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
    while app.world().get::<PageOpenDeferred>(request).is_some() {
        app.update();
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }

    assert!(app.world().get::<TabDirDecided>(tab).is_some());
    assert!(
        app.world()
            .get::<vmux_space::RepositoryNeedsWorktree>(tab)
            .is_some()
    );
    assert!(app.world().get::<WorkspaceCheckRequest>(request).is_none());
    assert!(app.world().get::<WorkspaceCheckTask>(request).is_none());
}

#[test]
fn opening_session_rebinds_the_ancestor_tab_workspace() {
    let mut world = World::new();
    world.insert_resource(AppSettings::default());
    world.insert_resource(Time::<()>::default());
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
        .run_system_once(move |mut opener: PageOpener| {
            opener.bind_workspace(stack, Path::new("/project"));
        })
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
            vmux_session::RunState::default(),
            vmux_session::AgentTurnMeta::default(),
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
            vmux_ecs::agent::AgentSessionRoot,
            vmux_ecs::team::Agent { sid: "sid".into() },
            vmux_ecs::team::Profile::registry("Codex", "codex"),
        ))
        .id();

    world
        .run_system_once(move |mut runtime: SessionRuntime| {
            runtime.cleanup(session);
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
    assert!(world.get::<vmux_session::RunState>(session).is_none());
    assert!(world.get::<vmux_session::AgentTurnMeta>(session).is_none());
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
            .get::<vmux_ecs::agent::AgentSessionRoot>(session)
            .is_none()
    );
    assert!(world.get::<vmux_ecs::team::Agent>(session).is_none());
    assert!(world.get::<vmux_ecs::team::Profile>(session).is_none());
}

#[test]
fn runtime_detach_preserves_queued_prompts() {
    let mut app = App::new();
    app.add_plugins(vmux_session::QueuePlugin);
    let world = app.world_mut();
    let session = world
        .spawn((
            Session,
            vmux_session::RunState::default(),
            vmux_session::AgentTurnMeta::default(),
            PromptQueue::default(),
        ))
        .id();
    world
        .run_system_once(move |mut queues: vmux_session::QueuedPrompts| {
            queues.enqueue(session, "keep me".into(), Vec::new(), false);
        })
        .unwrap();
    world
        .run_system_once(move |mut runtime: SessionRuntime| {
            runtime.detach(session);
        })
        .unwrap();
    world.flush();

    let prompt = world
        .run_system_once(move |queues: vmux_session::QueuedPromptReads| {
            queues.visible(session)[0].1.to_string()
        })
        .unwrap();
    assert_eq!(prompt, "keep me");
    assert!(world.get::<vmux_session::RunState>(session).is_none());
    assert!(world.get::<vmux_session::AgentTurnMeta>(session).is_none());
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
fn retry_reopens_the_same_session_and_preserves_its_resume_identity() {
    let mut app = App::new();
    app.add_plugins(super::NavigationPlugin);
    app.add_message::<vmux_ecs::PageOpenRequest>();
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
    app.world_mut().trigger(UiInput {
        webview: view,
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
        Route::Session(SessionId("same-session".into())).url()
    );
    assert!(matches!(opens[0].target, vmux_ecs::PageOpenTarget::Stack(parent) if parent == stack));
}
