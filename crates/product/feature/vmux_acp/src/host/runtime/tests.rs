use super::super::prompt_workspace::AcpWorkspaceState;
use bevy::ecs::system::RunSystemOnce;
use vmux_api::protocol::AcpSessionConfigValue;
use vmux_ecs::Cwd;
use vmux_ecs::ProcessId;

use super::*;

struct TestSession;

impl TestSession {
    fn bundle(agent: &str, sid: &str, cwd: impl Into<std::path::PathBuf>) -> impl Bundle {
        (
            Session,
            SessionId(sid.into()),
            AgentId(agent.into()),
            Cwd(cwd.into()),
            ProcessAnchor(ProcessId::new()),
        )
    }
}

struct DispatchFixture {
    app: App,
    session: Entity,
    _directory: tempfile::TempDir,
}

impl DispatchFixture {
    fn new(state: RunState) -> Self {
        let mut app = App::new();
        let directory = tempfile::tempdir().unwrap();
        app.add_plugins((
            MinimalPlugins,
            vmux_session::QueuePlugin,
            vmux_session::preferences::PreferencesPlugin,
            super::RuntimePlugin,
        ));
        app.world_mut()
            .write_message(vmux_session::preferences::ProfileRequested(
                directory.path().to_path_buf(),
            ));
        let session = app
            .world_mut()
            .spawn((
                TestSession::bundle("mock", "queue-session", "/tmp"),
                vmux_session::PromptQueue::default(),
                state,
            ))
            .id();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            app.update();
            if app
                .world_mut()
                .run_system_once(
                    |preferences: crate::host::model_selection::AgentPreferences| {
                        preferences.ready(crate::host::model_selection::Kind::Modes)
                    },
                )
                .unwrap()
            {
                break;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "dispatch preferences did not load"
            );
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        Self {
            app,
            session,
            _directory: directory,
        }
    }

    fn enqueue(
        &mut self,
        session: Entity,
        text: &str,
        media: Vec<vmux_api::protocol::AgentAttachment>,
    ) {
        let text = text.to_string();
        self.app
            .world_mut()
            .run_system_once(move |mut queues: QueuedPrompts| {
                queues.enqueue(session, text.clone(), media.clone(), false);
            })
            .unwrap();
    }

    fn requests(&mut self) -> Vec<ServiceRequest> {
        self.app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .collect()
    }
}

#[test]
fn queued_work_waits_for_preparation_and_authentication_to_finish() {
    for stage in 0..3 {
        let mut fixture = DispatchFixture::new(RunState::Idle);
        let preparation = match stage {
            0 => vmux_session::Preparation::starting(),
            1 => vmux_session::Preparation::installing("Install".into(), None),
            _ => vmux_session::Preparation::default(),
        };
        fixture.app.world_mut().entity_mut(fixture.session).insert((
            AcpSpawnQueued,
            preparation,
            vmux_session::Authentication {
                active: stage == 2,
                ..Default::default()
            },
        ));
        fixture.enqueue(fixture.session, "queued work", Vec::new());
        fixture.app.update();
        assert!(fixture.requests().is_empty());
        fixture.app.world_mut().entity_mut(fixture.session).insert((
            vmux_session::Preparation::default(),
            vmux_session::Authentication::default(),
        ));
        fixture.app.update();
        assert!(
            matches!(fixture.requests().as_slice(), [ServiceRequest(ClientMessage::Shared(SharedMessage::AgentInput { text, .. }))] if text == "queued work")
        );
        fixture.app.update();
        assert!(fixture.requests().is_empty());
    }
}

#[test]
fn queued_prompt_waits_for_acp_spawn_request() {
    let mut fixture = DispatchFixture::new(RunState::Idle);
    fixture.enqueue(fixture.session, "first", Vec::new());
    fixture.enqueue(fixture.session, "second", Vec::new());
    fixture.app.update();
    assert!(fixture.requests().is_empty());
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.session)
        .insert(AcpSpawnQueued);
    fixture.app.update();
    let requests = fixture.requests();
    assert!(
        matches!(requests.as_slice(), [ServiceRequest(ClientMessage::Shared(SharedMessage::AgentInput { sid, text, .. }))] if sid == "queue-session" && text == "first")
    );
    assert!(matches!(
        fixture.app.world().get::<RunState>(fixture.session),
        Some(RunState::Streaming)
    ));
    fixture.app.update();
    assert!(fixture.requests().is_empty());
    *fixture
        .app
        .world_mut()
        .get_mut::<RunState>(fixture.session)
        .unwrap() = RunState::Idle;
    fixture.app.update();
    let requests = fixture.requests();
    assert!(
        matches!(requests.as_slice(), [ServiceRequest(ClientMessage::Shared(SharedMessage::AgentInput { text, .. }))] if text == "second")
    );
}

#[test]
fn refused_dispatch_retains_the_prompt_until_the_session_is_rearmed() {
    let mut fixture = DispatchFixture::new(RunState::Errored);
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.session)
        .insert(vmux_session::RunError(
            "thread already has an active writer".into(),
        ));
    fixture.enqueue(fixture.session, "retained", Vec::new());
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.session)
        .insert(AcpSpawnQueued);
    fixture.app.update();
    assert!(fixture.requests().is_empty());
    *fixture
        .app
        .world_mut()
        .get_mut::<RunState>(fixture.session)
        .unwrap() = RunState::Idle;
    fixture.app.update();
    let requests = fixture.requests();
    assert!(
        matches!(requests.as_slice(), [ServiceRequest(ClientMessage::Shared(SharedMessage::AgentInput { text, .. }))] if text == "retained")
    );
}

#[test]
fn flushed_dispatch_keeps_attachment_order_and_other_sessions_separate() {
    let mut fixture = DispatchFixture::new(RunState::Idle);
    let first = vmux_api::protocol::AgentAttachment {
        path: "/tmp/first.png".into(),
        name: "first".into(),
        mime_type: "image/png".into(),
        size: 1,
    };
    let second = vmux_api::protocol::AgentAttachment {
        path: "/tmp/second.png".into(),
        name: "second".into(),
        mime_type: "image/png".into(),
        size: 2,
    };
    fixture.enqueue(fixture.session, "first", vec![first.clone()]);
    fixture.enqueue(fixture.session, "second", vec![second.clone()]);
    let session = fixture.session;
    assert!(
        fixture
            .app
            .world_mut()
            .run_system_once(move |mut queues: QueuedPrompts| queues.request_flush(session))
            .unwrap()
    );
    fixture
        .app
        .world_mut()
        .entity_mut(session)
        .insert(AcpSpawnQueued);
    let other = fixture
        .app
        .world_mut()
        .spawn((
            TestSession::bundle("mock", "other", "/tmp"),
            vmux_session::PromptQueue::default(),
            RunState::Idle,
            AcpSpawnQueued,
        ))
        .id();
    fixture.enqueue(other, "third", Vec::new());
    fixture.app.update();
    let mut inputs = Vec::new();
    for request in fixture.requests() {
        let ServiceRequest(ClientMessage::Shared(SharedMessage::AgentInput {
            sid,
            text,
            attachments,
            ..
        })) = request
        else {
            panic!("unexpected provider request");
        };
        inputs.push((sid, text, attachments));
    }
    inputs.sort_by(|left, right| left.0.cmp(&right.0));
    assert_eq!(
        inputs,
        [
            ("other".into(), "third".into(), Vec::new()),
            (
                "queue-session".into(),
                "first\n\nsecond".into(),
                vec![first, second]
            ),
        ]
    );
}

#[test]
fn queued_prompts_wait_for_stored_modes_and_use_current_agent_preferences_once() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(
        directory.path().join("agent-modes.json"),
        r#"{"one":{"selected":"auto","modes":[{"id":"auto","name":"Auto"},{"id":"ask","name":"Ask"}]},"two":{"selected":"ask","modes":[]}}"#,
    )
    .unwrap();
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(directory.path().join(".agent-modes.json.lock"))
        .unwrap();
    lock.lock().unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy::app::TaskPoolPlugin::default(),
        vmux_session::preferences::PreferencesPlugin,
        vmux_session::QueuePlugin,
        super::RuntimePlugin,
    ));
    app.world_mut()
        .write_message(vmux_session::preferences::ProfileRequested(
            directory.path().to_path_buf(),
        ));
    let mut entities = Vec::new();
    for (agent, sid, text) in [("one", "s1", "first"), ("two", "s2", "second")] {
        let entity = app
            .world_mut()
            .spawn((
                TestSession::bundle(agent, sid, directory.path()),
                RunState::Idle,
                AcpSpawnQueued,
            ))
            .id();
        let text = text.to_string();
        app.world_mut()
            .run_system_once(move |mut queues: QueuedPrompts| {
                queues.enqueue(entity, text.clone(), Vec::new(), false)
            })
            .unwrap();
        entities.push(entity);
    }
    app.update();
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .count(),
        0
    );
    for entity in &entities {
        assert_eq!(
            app.world_mut()
                .run_system_once({
                    let entity = *entity;
                    move |rows: vmux_session::QueuedPromptReads| rows.visible(entity).len()
                })
                .unwrap(),
            1
        );
    }
    drop(lock);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let mut dispatched = Vec::new();
    loop {
        app.update();
        for ServiceRequest(request) in app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
        {
            let ClientMessage::Shared(SharedMessage::AgentInput {
                sid,
                text,
                preferred_mode,
                ..
            }) = request
            else {
                panic!("unexpected service request: {request:?}");
            };
            dispatched.push((sid, text, preferred_mode));
        }
        if dispatched.len() == 2 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "queued prompts did not dispatch"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    dispatched.sort();
    assert_eq!(
        dispatched,
        vec![
            ("s1".into(), "first".into(), Some("auto".into())),
            ("s2".into(), "second".into(), Some("ask".into())),
        ]
    );
    for entity in &entities {
        assert!(
            app.world_mut()
                .run_system_once({
                    let entity = *entity;
                    move |rows: vmux_session::QueuedPromptReads| rows.visible(entity).is_empty()
                })
                .unwrap()
        );
        assert!(matches!(
            app.world().get::<RunState>(*entity),
            Some(RunState::Streaming)
        ));
    }
    app.update();
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .count(),
        0
    );
    app.world_mut()
        .write_message(vmux_session::preferences::RememberMode {
            agent_id: "one".into(),
            mode_id: "ask".into(),
        });
    app.world_mut()
        .run_system_once({
            let entity = entities[0];
            move |mut queues: QueuedPrompts| {
                queues.enqueue(entity, "next".into(), Vec::new(), false)
            }
        })
        .unwrap();
    app.world_mut()
        .entity_mut(entities[0])
        .insert(RunState::Idle);
    app.update();
    let requests = app
        .world_mut()
        .resource_mut::<Messages<ServiceRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert!(matches!(
        requests.as_slice(),
        [ServiceRequest(ClientMessage::Shared(SharedMessage::AgentInput {
            sid, text, preferred_mode: Some(mode), ..
        }))] if sid == "s1" && text == "next" && mode == "ask"
    ));
}

#[test]
fn unbound_workspace_context_requires_project_selection_before_file_access() {
    let policy = crate::policy::AcpWorkspacePolicy::bundled();
    let context =
        PromptWorkspace::prompt(&policy, None, Some(AcpWorkspaceState::Unbound), false).unwrap();

    assert!(context.contains("Before accessing project files"));
    assert!(context.contains("vmux project select"));
    assert!(context.contains("vmux ask"));
    assert!(context.contains("explicit user approval"));
    assert!(context.contains("~/.vmux/projects/<remote-host>"));
    assert!(context.contains("~/.vmux/projects/local/<project>"));
    assert!(context.contains("create the empty directory"));
    assert!(context.contains("use the new project root directly"));
    assert!(context.contains("Do not search the user's home directory"));
    assert!(context.contains("open the picker"));
}

#[test]
fn repository_context_defers_worktree_until_mutation() {
    let policy = crate::policy::AcpWorkspacePolicy::bundled();
    let context = PromptWorkspace::prompt(
        &policy,
        None,
        Some(AcpWorkspaceState::RepositoryNeedsWorktree),
        false,
    )
    .unwrap();

    assert!(context.contains("Reading and inspection are allowed"));
    assert!(context.contains("Never run `vmux project worktree`"));
    assert!(context.contains("Immediately before the first edit"));
    assert!(context.contains("vmux project worktree"));
    assert!(context.contains("vmux ask"));
    assert!(context.contains("Never run git worktree add"));
}

#[test]
fn pending_worktree_context_requires_waiting_for_activation() {
    let policy = crate::policy::AcpWorkspacePolicy::bundled();
    let context = PromptWorkspace::prompt(
        &policy,
        Some("prior conversation".into()),
        Some(AcpWorkspaceState::PendingWorktree),
        false,
    )
    .unwrap();

    assert!(context.starts_with("prior conversation\n\n"));
    assert!(context.contains("activation is pending"));
    assert!(context.contains("Wait for vmux"));
    assert!(context.contains("before inspecting"));
}

#[test]
fn bound_workspace_keeps_only_handoff_context() {
    let policy = crate::policy::AcpWorkspacePolicy::bundled();
    assert_eq!(
        PromptWorkspace::prompt(
            &policy,
            Some("prior conversation".into()),
            Some(AcpWorkspaceState::Bound),
            false,
        )
        .as_deref(),
        Some("prior conversation")
    );
}

#[test]
fn first_turn_injects_concise_cli_index_instead_of_title_tool_instruction() {
    let policy = crate::policy::AcpWorkspacePolicy::bundled();
    let context =
        PromptWorkspace::prompt(&policy, None, Some(AcpWorkspaceState::Bound), true).unwrap();

    assert!(context.contains("VMUX CLI:"));
    assert!(context.contains("VMUX_ANCHOR"));
    assert!(context.contains("VMUX_PROFILE"));
    assert!(context.contains("vmux <domain> --help"));
    assert!(!context.contains("set_conversation_title"));
}

#[test]
fn ancestor_workspace_state_tracks_pending_and_bound_tab() {
    let mut app = App::new();
    let tab = app
        .world_mut()
        .spawn(Tab {
            name: "Tab 1".into(),
            startup_dir: None,
        })
        .id();
    let session = app.world_mut().spawn(Session).id();
    app.world_mut()
        .spawn((EntityTarget::<Session>::new(session), ChildOf(tab)));
    let state = |world: &mut World| {
        world
            .run_system_once(move |workspace: PromptWorkspace| workspace.state(session))
            .unwrap()
    };

    assert_eq!(state(app.world_mut()), Some(AcpWorkspaceState::Unbound));
    app.world_mut()
        .entity_mut(tab)
        .insert(vmux_space::PendingProject("/repo".into()));
    assert_eq!(
        state(app.world_mut()),
        Some(AcpWorkspaceState::PendingWorktree)
    );
    app.world_mut().entity_mut(tab).insert((
        Tab {
            name: "Tab 1".into(),
            startup_dir: Some("/repo".into()),
        },
        vmux_space::RepositoryNeedsWorktree,
    ));
    assert_eq!(
        state(app.world_mut()),
        Some(AcpWorkspaceState::RepositoryNeedsWorktree)
    );
    app.world_mut()
        .entity_mut(tab)
        .insert(TabWorkspace {
            project_dir: "/repo".into(),
        })
        .remove::<vmux_space::RepositoryNeedsWorktree>();
    assert_eq!(state(app.world_mut()), Some(AcpWorkspaceState::Bound));
}

#[test]
fn acp_workspace_update_rebinds_only_matching_tab() {
    let repo = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        let status = std::process::Command::new("git")
            .current_dir(repo.path())
            .args(args)
            .env("GIT_CONFIG_GLOBAL", "/dev/null")
            .env("GIT_CONFIG_SYSTEM", "/dev/null")
            .env_remove("GIT_DIR")
            .env_remove("GIT_WORK_TREE")
            .status()
            .unwrap();
        assert!(status.success(), "git {args:?} failed");
    };
    git(&["init", "-q", "-b", "main"]);
    git(&["config", "user.email", "t@example.com"]);
    git(&["config", "user.name", "Test"]);
    git(&["config", "commit.gpgsign", "false"]);
    std::fs::write(repo.path().join("seed.txt"), "seed\n").unwrap();
    git(&["add", "seed.txt"]);
    git(&["commit", "-qm", "init"]);
    let worktree_parent = tempfile::tempdir().unwrap();
    let worktree = worktree_parent.path().join("quiet-amber-wolf");
    vmux_git::worktree::CheckoutInfo::try_from(repo.path())
        .unwrap()
        .add_worktree(&worktree, "vibe/quiet-amber-wolf", "main")
        .unwrap();
    let project_dir = repo.path().canonicalize().unwrap();
    let worktree_dir = worktree.canonicalize().unwrap();
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_session::SessionDomainPlugin,
        super::RuntimePlugin,
    ));
    let tab = app
        .world_mut()
        .spawn((
            Tab {
                name: "matching".into(),
                startup_dir: Some(project_dir.to_string_lossy().into_owned()),
            },
            TabWorkspace {
                project_dir: project_dir.to_string_lossy().into_owned(),
            },
        ))
        .id();
    let session = app
        .world_mut()
        .spawn(TestSession::bundle(
            "mistral-vibe",
            "matching-sid",
            project_dir.clone(),
        ))
        .id();
    app.world_mut()
        .spawn((EntityTarget::<Session>::new(session), ChildOf(tab)));
    let unrelated_tab = app
        .world_mut()
        .spawn(Tab {
            name: "unrelated".into(),
            startup_dir: Some(project_dir.to_string_lossy().into_owned()),
        })
        .id();
    app.world_mut()
        .resource_mut::<Messages<crate::host::event::AcpWorkspaceChanged>>()
        .write(crate::host::event::AcpWorkspaceChanged {
            sid: "matching-sid".into(),
            branch: "vibe/quiet-amber-wolf".into(),
            cwd: worktree_dir.to_string_lossy().into_owned(),
            workspace_cwd: project_dir.to_string_lossy().into_owned(),
        });

    app.update();

    assert_eq!(app.world().get::<Cwd>(session).unwrap().0, worktree_dir);
    assert_eq!(
        app.world().get::<Tab>(tab).unwrap().startup_dir.as_deref(),
        Some(worktree_dir.to_string_lossy().as_ref())
    );
    assert_eq!(
        app.world()
            .get::<Tab>(unrelated_tab)
            .unwrap()
            .startup_dir
            .as_deref(),
        Some(project_dir.to_string_lossy().as_ref())
    );

    let background = app
        .world_mut()
        .spawn(TestSession::bundle(
            "mistral-vibe",
            "background-sid",
            project_dir.clone(),
        ))
        .id();
    app.world_mut()
        .resource_mut::<Messages<crate::host::event::AcpWorkspaceChanged>>()
        .write(crate::host::event::AcpWorkspaceChanged {
            sid: "background-sid".into(),
            branch: "vibe/quiet-amber-wolf".into(),
            cwd: worktree_dir.to_string_lossy().into_owned(),
            workspace_cwd: project_dir.to_string_lossy().into_owned(),
        });

    app.update();

    assert_eq!(app.world().get::<Cwd>(background).unwrap().0, worktree_dir);
}

#[test]
fn live_acp_identity_updates_only_matching_profile() {
    let mut app = App::new();
    app.add_plugins(bevy::app::TaskPoolPlugin::default());
    app.add_plugins(super::RuntimePlugin);
    let matching = app
        .world_mut()
        .spawn((
            TestSession::bundle("antigravity", "s1", "/tmp"),
            Profile::registry("Configured", "antigravity")
                .with_icon(Some("https://cdn.example/antigravity.svg".into())),
        ))
        .id();
    let unrelated = app
        .world_mut()
        .spawn((
            TestSession::bundle("claude", "s2", "/tmp"),
            Profile::registry("Claude", "claude"),
        ))
        .id();

    app.world_mut().write_message(AcpAgentInfo {
        sid: "s1".into(),
        name: "Antigravity".into(),
    });
    app.update();

    assert_eq!(
        app.world().get::<Profile>(matching).unwrap().name,
        "Antigravity"
    );
    assert_eq!(
        app.world()
            .get::<Profile>(matching)
            .unwrap()
            .icon
            .as_deref(),
        Some("https://cdn.example/antigravity.svg")
    );
    assert_eq!(
        app.world().get::<Profile>(unrelated).unwrap().name,
        "Claude"
    );

    app.world_mut().write_message(AcpAgentInfo {
        sid: "s1".into(),
        name: "   ".into(),
    });
    app.update();

    assert_eq!(
        app.world().get::<Profile>(matching).unwrap().name,
        "Antigravity"
    );
}

#[test]
fn live_acp_config_state_updates_only_matching_session() {
    let mut app = App::new();
    app.add_plugins(bevy::app::TaskPoolPlugin::default());
    app.add_plugins(super::RuntimePlugin);
    let matching = app
        .world_mut()
        .spawn(TestSession::bundle("claude", "s1", "/tmp"))
        .id();
    let unrelated = app
        .world_mut()
        .spawn(TestSession::bundle("codex", "s2", "/tmp"))
        .id();

    app.world_mut().write_message(AcpSessionConfigSnapshot {
        sid: "s1".into(),
        configs: vec![AcpSessionConfig {
            config_id: Some("model".into()),
            name: "Model".into(),
            description: None,
            category: Some("model".into()),
            current_value: "sonnet".into(),
            values: vec![AcpSessionConfigValue {
                value: "sonnet".into(),
                name: "Claude Sonnet".into(),
                description: None,
                group: None,
            }],
        }],
    });
    app.update();

    let model = model_config(app.world(), matching);
    let pending = pending_for(&mut app, matching);
    let display = pending
        .iter()
        .find(|entry| entry.config_id == model.config_id)
        .map(|entry| entry.value.as_str())
        .unwrap_or(model.current_value.as_str());
    assert_eq!(
        AcpSessionConfigState::display_name(&model, display),
        "Claude Sonnet"
    );
    assert!(pending.is_empty());
    assert!(
        app.world()
            .get::<AcpSessionConfigState>(unrelated)
            .is_none()
    );
}

fn model_config(world: &World, session: Entity) -> AcpSessionConfig {
    world
        .get::<AcpSessionConfigState>(session)
        .unwrap()
        .category("model")
        .unwrap()
        .clone()
}

fn pending_for(app: &mut App, session: Entity) -> Vec<PendingAcpSessionConfig> {
    app.world_mut()
        .query::<(&ChildOf, &PendingAcpSessionConfig)>()
        .iter(app.world())
        .filter(|(parent, _)| parent.parent() == session)
        .map(|(_, entry)| entry.clone())
        .collect()
}

#[test]
fn config_results_preserve_latest_pending_selection() {
    let values = ["default", "opus", "fable"]
        .into_iter()
        .map(|value| AcpSessionConfigValue {
            value: value.into(),
            name: value.into(),
            description: None,
            group: None,
        })
        .collect::<Vec<_>>();
    let mut app = App::new();
    app.add_message::<AcpSessionConfigSnapshot>()
        .add_message::<AcpSessionConfigSelectionResult>()
        .add_systems(Update, (config, selection).chain());
    let entity = app
        .world_mut()
        .spawn((
            TestSession::bundle("claude", "s1", "/tmp"),
            AcpSessionConfigState {
                configs: vec![AcpSessionConfig {
                    config_id: Some("model".into()),
                    name: "Model".into(),
                    description: None,
                    category: Some("model".into()),
                    current_value: "default".into(),
                    values: values.clone(),
                }],
            },
        ))
        .id();
    app.world_mut().spawn((
        ChildOf(entity),
        PendingAcpSessionConfig {
            request_id: 2,
            config_id: Some("model".into()),
            value: "fable".into(),
        },
    ));
    app.world_mut().spawn((
        ChildOf(entity),
        InitialAcpSessionConfig {
            config_id: Some("model".into()),
            value: "default".into(),
        },
    ));

    app.world_mut().write_message(AcpSessionConfigSnapshot {
        sid: "s1".into(),
        configs: vec![AcpSessionConfig {
            config_id: Some("model".into()),
            name: "Model".into(),
            description: None,
            category: Some("model".into()),
            current_value: "opus".into(),
            values,
        }],
    });
    app.update();

    let model = model_config(app.world(), entity);
    let pending = pending_for(&mut app, entity);
    assert_eq!(model.current_value, "opus");
    assert_eq!(pending[0].request_id, 2);
    assert_eq!(
        AcpSessionConfigState::display_name(&model, &pending[0].value),
        "fable"
    );

    app.world_mut()
        .write_message(AcpSessionConfigSelectionResult {
            sid: "s1".into(),
            request_id: 1,
            config_id: Some("model".into()),
            value: "fable".into(),
            succeeded: false,
        });
    app.update();
    assert_eq!(pending_for(&mut app, entity)[0].request_id, 2);

    app.world_mut()
        .write_message(AcpSessionConfigSelectionResult {
            sid: "s1".into(),
            request_id: 2,
            config_id: Some("model".into()),
            value: "fable".into(),
            succeeded: false,
        });
    app.update();
    let model = model_config(app.world(), entity);
    assert!(pending_for(&mut app, entity).is_empty());
    assert_eq!(
        AcpSessionConfigState::display_name(&model, &model.current_value),
        "opus"
    );

    app.world_mut().spawn((
        ChildOf(entity),
        PendingAcpSessionConfig {
            request_id: 3,
            config_id: Some("model".into()),
            value: "fable".into(),
        },
    ));
    app.world_mut()
        .write_message(AcpSessionConfigSelectionResult {
            sid: "s1".into(),
            request_id: 3,
            config_id: Some("model".into()),
            value: "fable".into(),
            succeeded: true,
        });
    app.update();
    let model = model_config(app.world(), entity);
    assert_eq!(model.current_value, "fable");
    assert!(pending_for(&mut app, entity).is_empty());
}

#[test]
fn plugin_builds_and_runs_without_panic() {
    let mut app = App::new();
    app.add_plugins(bevy::app::TaskPoolPlugin::default());
    app.add_plugins(super::RuntimePlugin);
    app.world_mut()
        .spawn(TestSession::bundle("vibe-acp", "s1", "/tmp"));
    app.update();
}

#[test]
fn mode_load_failure_is_visible_and_retry_dispatches_the_retained_prompt_once() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("agent-modes.json"), "{").unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy::app::TaskPoolPlugin::default(),
        vmux_session::QueuePlugin,
        vmux_session::preferences::PreferencesPlugin,
        super::RuntimePlugin,
    ));
    app.world_mut()
        .write_message(vmux_session::preferences::ProfileRequested(
            directory.path().to_path_buf(),
        ));
    let session = app
        .world_mut()
        .spawn((
            TestSession::bundle("one", "load-error", directory.path()),
            RunState::Idle,
            vmux_session::PromptQueue::default(),
            AcpSpawnQueued,
        ))
        .id();
    app.world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| {
            queues.enqueue(session, "retained".into(), Vec::new(), false);
        })
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        app.update();
        if matches!(
            app.world().get::<RunState>(session),
            Some(RunState::Errored)
        ) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "mode loading failure did not reach session state"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(
        app.world_mut()
            .run_system_once(move |queues: vmux_session::QueuedPromptReads| {
                queues.visible(session).len()
            })
            .unwrap(),
        1
    );
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .count(),
        0
    );
    std::fs::write(
        directory.path().join("agent-modes.json"),
        r#"{"one":{"selected":"ask","modes":[]}}"#,
    )
    .unwrap();
    app.world_mut()
        .write_message(vmux_session::preferences::RetryPreferences {
            kind: vmux_session::preferences::Kind::Modes,
        });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    let requests = loop {
        app.update();
        let requests = app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .collect::<Vec<_>>();
        if !requests.is_empty() {
            break requests;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "retained prompt did not recover after preference retry"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    };
    assert!(
        matches!(requests.as_slice(), [ServiceRequest(ClientMessage::Shared(SharedMessage::AgentInput { sid, text, preferred_mode: Some(mode), .. }))] if sid == "load-error" && text == "retained" && mode == "ask")
    );
    assert!(app.world().get::<PreferencesBlocked>(session).is_none());
    assert!(
        app.world_mut()
            .run_system_once(move |queues: QueuedPrompts| queues.empty(session))
            .unwrap()
    );
    app.update();
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .count(),
        0
    );
}
