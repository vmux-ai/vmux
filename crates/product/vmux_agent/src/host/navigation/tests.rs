use std::path::PathBuf;
use std::time::Duration;
use vmux_api::session::{AgentManagerRoute, SessionRouteUrl};

use crate::{AcpAgentConfig, AgentSettings};
use bevy_ecs::system::RunSystemOnce;
use vmux_contract::PageOpenTask;
use vmux_contract::layout::surface::Browser;
use vmux_contract::session::surface::{SetupTarget, SetupView};
use vmux_contract::session::{QueuedPromptReads, QueuedPrompts};
use vmux_contract::space::SpaceWorkspaces;
use vmux_ecs::UiEvent;
use vmux_git::worktree::InitCheckout;
use vmux_test::{Driver, TempDir};

use super::transition::{BeginInlineTransition, CaptureTransitionSnapshot, TransitionTarget};
use super::*;
use crate::host::acp::registry::{Distribution, RegistryAgent};
use crate::host::page_opener::RetryRequested;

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
    let previous = app.world_mut().spawn((Browser, ChildOf(stack))).id();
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
    let url = String::from(AgentManagerRoute {
        scheme: "vmux",
        agent: "codex",
    });
    let target = TransitionTarget(&Route::try_from(url.as_str()).ok().unwrap(), &url).metadata();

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
        url: String::from(SessionRouteUrl(&Route::Manager, "vmux")),
        title: "Sessions".into(),
        ..Default::default()
    };
    let view = app
        .world_mut()
        .spawn((
            PageMetadata {
                url: String::from(SessionRouteUrl(
                    &Route::Session(SessionId("stale".into())),
                    "vmux",
                )),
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
    assert!(app.world().get::<PageReady>(view).is_some());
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
    let repository = TempDir::new("vmux-acp-nav-repo").unwrap();
    CheckoutInfo::try_from(InitCheckout(repository.path())).unwrap();
    let path = repository.path().to_string_lossy().into_owned();
    let mut app = App::new();
    app.init_resource::<vmux_git::Runtime>().add_systems(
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

    Driver(&mut app)
        .drive_until(Duration::from_secs(2), |world| {
            world.get::<PageOpenDeferred>(request).is_none()
        })
        .expect("workspace check should release PageOpenDeferred");

    assert!(app.world().get::<TabDirDecided>(tab).is_some());
    assert!(app.world().get::<RepositoryNeedsWorktree>(tab).is_some());
    assert!(app.world().get::<PendingWorkspaceCheck>(request).is_none());
    assert!(app.world().get::<WorkspaceCheckTask>(request).is_none());
}

#[test]
fn opening_session_rebinds_the_ancestor_tab_workspace() {
    let old_dir = TempDir::new("rebind-old").unwrap();
    let new_dir = TempDir::new("rebind-new").unwrap();
    let old_path = old_dir.path().to_string_lossy().into_owned();
    let new_path = new_dir.path().to_string_lossy().into_owned();
    let mut app = App::new();
    app.add_message::<SwapStackSession>().add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        NavigationPlugin,
    ));
    app.world_mut().spawn(AgentSettings {
        acp: vec![AcpAgentConfig {
            id: "claude-acp".into(),
            name: "Claude".into(),
            command: String::new(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: None,
            version: None,
        }],
        ..Default::default()
    });
    app.world_mut().spawn(SpaceWorkspaces::default());
    app.world_mut().spawn((
        Session,
        SessionId("s-rebind".into()),
        Name::new("Rebind"),
        Cwd(new_dir.path().to_path_buf()),
        AgentId("claude-acp".into()),
        vmux_ecs::ProcessAnchor(vmux_ecs::ProcessId::default()),
    ));
    let tab = app
        .world_mut()
        .spawn((
            Tab {
                startup_dir: Some(old_path.clone()),
                ..Default::default()
            },
            TabWorkspace {
                project_dir: old_path,
            },
            TabDirDecided,
        ))
        .id();
    let nav = vmux_ecs::PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((ChildOf(tab), vmux_contract::PageNavigation(nav)))
        .id();
    app.world_mut().spawn(PageOpenTask {
        id: nav,
        stack,
        url: String::from(SessionRouteUrl(
            &Route::Session(SessionId("s-rebind".into())),
            "vmux",
        )),
        request_id: None,
    });

    app.update();

    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(new_path.as_str())
    );
    assert_eq!(
        app.world().get::<TabWorkspace>(tab).unwrap().project_dir,
        new_path
    );
}

#[test]
fn runtime_cleanup_removes_every_transient_component() {
    let mut app = App::new();
    app.add_message::<vmux_ecs::PageOpenRequest>()
        .add_observer(cleanup);
    let session = app
        .world_mut()
        .spawn((
            AcpSessionId("acp-session".into()),
            vmux_ecs::ProcessAnchor(vmux_ecs::ProcessId::default()),
            AcpLaunchStarted,
            RunState::default(),
            AgentTurnMeta::default(),
            PromptQueue::default(),
            AcpSessionConfigState::default(),
            ErrorSurfaced,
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
            AgentSessionRoot,
            team::Agent { sid: "sid".into() },
            team::Profile::from(("Codex", "codex")),
        ))
        .id();

    app.world_mut().trigger(Cleanup { entity: session });
    app.update();
    let world = app.world();

    assert!(world.get::<AcpSessionId>(session).is_none());
    assert!(world.get::<vmux_ecs::ProcessAnchor>(session).is_none());
    assert!(world.get::<AcpLaunchStarted>(session).is_none());
    assert!(world.get::<RunState>(session).is_none());
    assert!(world.get::<AgentTurnMeta>(session).is_none());
    assert!(world.get::<PromptQueue>(session).is_none());
    assert!(world.get::<AcpSessionConfigState>(session).is_none());
    assert!(world.get::<ErrorSurfaced>(session).is_none());
    assert!(world.get::<ImportedConversation>(session).is_none());
    assert!(
        world
            .get::<super::super::handoff::PendingHandoff>(session)
            .is_none()
    );
    assert!(world.get::<AgentSessionRoot>(session).is_none());
    assert!(world.get::<team::Agent>(session).is_none());
    assert!(world.get::<team::Profile>(session).is_none());
}

#[test]
fn runtime_detach_preserves_queued_prompts() {
    let mut app = App::new();
    app.add_plugins(vmux_session::QueuePlugin)
        .add_message::<SwapStackSession>()
        .add_systems(Update, swap);
    app.world_mut().spawn(AgentSettings::default());
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("s1".into()),
            Name::new("Session"),
            Cwd(PathBuf::from("/tmp")),
            RunState::default(),
            AgentTurnMeta::default(),
            PromptQueue::default(),
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();
    app.world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| {
            queues.enqueue(session, "keep me".into(), Vec::new(), false);
        })
        .unwrap();
    app.world_mut().write_message(SwapStackSession {
        stack,
        target_agent: "claude".into(),
        cwd: PathBuf::new(),
        handoff: None,
    });
    app.update();
    let world = app.world_mut();

    let prompt = world
        .run_system_once(move |queues: QueuedPromptReads| queues.visible(session)[0].1.to_string())
        .unwrap();
    assert_eq!(prompt, "keep me");
    assert!(world.get::<RunState>(session).is_none());
    assert!(world.get::<AgentTurnMeta>(session).is_none());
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
    assert_eq!(
        requests[0].url,
        String::from(SessionRouteUrl(&Route::Manager, "vmux"))
    );
    assert!(matches!(
        requests[0].target,
        vmux_ecs::PageOpenTarget::Stack(entity) if entity == stack
    ));
}

#[test]
fn setup_route_does_not_prepare_a_work_conversation() {
    assert_eq!(
        Route::try_from(String::from(SessionRouteUrl(&Route::Setup, "vmux")).as_str()).ok(),
        Some(Route::Setup)
    );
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
        url: String::from(SessionRouteUrl(&Route::Manager, "vmux")),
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
                vmux_ecs::ProcessAnchor(vmux_ecs::ProcessId::default()),
                AcpLaunchStarted,
                AcpSpawnQueued,
            ))
            .id();
        let stack = app
            .world_mut()
            .spawn(EntityTarget::<Session>::new(session))
            .id();
        let view = app.world_mut().spawn((SessionView, ChildOf(stack))).id();
        if setup == 1 {
            app.world_mut().entity_mut(view).insert(SetupView);
        } else if setup == 2 {
            app.world_mut().entity_mut(stack).insert(SetupTarget);
        }
        app.world_mut().trigger(UiEvent {
            page: view,
            payload: ChatRetrySession,
        });
        app.world_mut().flush();
        assert!(app.world().get::<RetryRequested>(session).is_some());
        assert!(app.world().get::<AcpSpawnQueued>(session).is_none());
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
                String::from(SessionRouteUrl(
                    &Route::Session(SessionId("same-session".into())),
                    "vmux",
                ))
            } else {
                String::from(SessionRouteUrl(&Route::Setup, "vmux"))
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
            PageReady,
            ChildOf(stack),
        ))
        .id();
    let route = Route::Session(SessionId("next-session".into()));
    let task = PageOpenTask {
        id: next_nav,
        stack,
        url: String::from(SessionRouteUrl(&route, "vmux")),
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

    assert!(app.world().get::<PageReady>(view).is_some());
    assert!(app.world().get::<SessionView>(view).is_some());
    assert_eq!(
        app.world()
            .get::<StartInlineTransition>(stack)
            .and_then(|t| t.navigation),
        Some(next_nav)
    );
}
