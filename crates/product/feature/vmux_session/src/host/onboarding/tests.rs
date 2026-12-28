use super::*;
use crate::onboarding::AgentOption;
use vmux_profile::{ProjectsDirectory, ProjectsRoot};
use vmux_test::TestTempDir;

fn load_draft(path: &std::path::Path) -> Draft {
    match std::fs::read(path)
        .ok()
        .and_then(|bytes| serde_json::from_slice::<Draft>(&bytes).ok())
    {
        Some(mut draft) => {
            if draft.schema != 2 {
                draft.schema = 2;
                draft.session_id.clear();
                draft.dirty = true;
            }
            draft
        }
        None => Draft::default(),
    }
}

fn save_draft(draft: &Draft, path: &std::path::Path) -> Result<(), String> {
    let bytes = serde_json::to_vec(draft).map_err(|error| error.to_string())?;
    vmux_path::AtomicFile::write(path, &bytes).map_err(|error| error.to_string())
}

struct Setup {
    app: App,
    owner: Entity,
    stack: Entity,
    view: Entity,
    session: Entity,
}

impl Setup {
    fn delivered(event: On<vmux_ecs::UiEmitEvent>) {
        event.event().receipt.mark_delivered();
    }

    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins(OnboardingPlugin)
            .add_observer(Self::delivered);
        app.world_mut().spawn(vmux_api::UiEventPermissions {
            url: crate::route::SETUP_URL,
            owns_subtree: false,
            permissions: &["OnboardingUiState"],
        });
        app.world_mut().spawn(vmux_api::UiEventPermissions {
            url: "vmux://start/",
            owns_subtree: false,
            permissions: &["SetupReadinessUiState"],
        });
        app.update();
        let owner = app
            .world_mut()
            .query_filtered::<Entity, With<Draft>>()
            .single(app.world())
            .unwrap();
        app.world_mut().entity_mut(owner).insert(Draft {
            agent_id: "chosen".into(),
            session_id: "setup-session".into(),
            setup_started: true,
            ..Default::default()
        });
        let session = app
            .world_mut()
            .spawn((
                crate::Session,
                crate::SessionId("setup-session".into()),
                crate::AgentId("chosen".into()),
                crate::SetupPending,
                crate::RunState::Errored,
                crate::RunError("cancelled".into()),
            ))
            .id();
        let stack = app
            .world_mut()
            .spawn((
                vmux_ecs::EntityTarget::<crate::Session>::new(session),
                SetupTarget,
            ))
            .id();
        let view = app
            .world_mut()
            .spawn((
                vmux_ecs::page::HostsPage,
                SetupView,
                super::super::SessionView,
                ChildOf(stack),
                vmux_ecs::PageMetadata {
                    url: crate::Route::Setup.url("vmux"),
                    ..Default::default()
                },
            ))
            .id();
        app.world_mut().entity_mut(view).insert((
            vmux_ecs::UiIpcGeneration(1),
            vmux_ecs::UiIpcNavigationRevision(1),
            vmux_ecs::UiIpcEpoch(1),
            vmux_ecs::UiIpcReady,
        ));
        app.update();
        Self {
            app,
            owner,
            stack,
            view,
            session,
        }
    }
}

#[test]
fn confirmed_choices_are_persisted_once_and_reject_another_session() {
    let mut app = App::new();
    app.add_plugins(OnboardingPlugin);
    let owner = app
        .world_mut()
        .spawn((
            Draft {
                setup_started: true,
                agent_id: "chosen".into(),
                session_id: "current".into(),
                ..Default::default()
            },
            Catalog(vec![AgentOption {
                id: "chosen".into(),
                key_variable: "TEST_KEY".into(),
                ..Default::default()
            }]),
        ))
        .id();
    let session = app
        .world_mut()
        .spawn((
            crate::Session,
            crate::SessionId("current".into()),
            crate::AgentId("chosen".into()),
            crate::Authentication {
                active: true,
                ..Default::default()
            },
        ))
        .id();
    let other = app
        .world_mut()
        .spawn((
            crate::Session,
            crate::SessionId("other".into()),
            crate::AgentId("chosen".into()),
        ))
        .id();
    app.world_mut()
        .trigger(AuthenticationChosen { entity: other });
    assert!(app.world().get::<Draft>(owner).unwrap().replies.is_empty());
    app.world_mut()
        .trigger(AuthenticationChosen { entity: session });
    let stack = app
        .world_mut()
        .spawn(vmux_ecs::EntityTarget::<crate::Session>::new(session))
        .id();
    let view = app
        .world_mut()
        .spawn((
            super::super::SessionView,
            vmux_ecs::PageMetadata {
                url: crate::Route::Setup.url("vmux"),
                ..Default::default()
            },
            ChildOf(stack),
        ))
        .id();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: view,
        payload: ChatKeyEntryChanged { requested: true },
    });
    app.world_mut()
        .get_mut::<crate::Authentication>(session)
        .unwrap()
        .pending = true;
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: view,
        payload: ChatKeyEntryChanged { requested: true },
    });
    let directory = TestTempDir::new("vmux-session-onboarding").unwrap();
    let path = directory.path().join("onboarding.json");
    save_draft(app.world().get::<Draft>(owner).unwrap(), &path).unwrap();
    let restored = load_draft(&path);
    assert!(restored.key_entry_requested);
    let actual: Vec<_> = restored
        .replies
        .iter()
        .map(|reply| (reply.label_key.as_str(), reply.value.as_str()))
        .collect();
    assert_eq!(
        actual,
        [("onboarding-connect", ""), ("onboarding-use-key", "")]
    );
}

#[test]
fn start_readiness_follows_setup_pending_and_pause_instead_of_installation() {
    let mut setup = Setup::new();
    setup.app.world_mut().spawn(vmux_api::UiEventPermissions {
        url: "vmux://start/",
        owns_subtree: false,
        permissions: &["SetupReadinessUiState"],
    });
    let parent = setup.app.world_mut().spawn_empty().id();
    let start = setup
        .app
        .world_mut()
        .spawn((
            vmux_ecs::page::HostsPage,
            ChildOf(parent),
            vmux_ecs::PageMetadata {
                url: "vmux://start/".into(),
                ..Default::default()
            },
        ))
        .id();
    setup.app.world_mut().entity_mut(start).insert((
        vmux_ecs::UiIpcGeneration(1),
        vmux_ecs::UiIpcNavigationRevision(1),
        vmux_ecs::UiIpcEpoch(1),
        vmux_ecs::UiIpcReady,
    ));
    setup.app.update();
    assert!(
        (setup
            .app
            .world()
            .get::<vmux_ecs::UiState<vmux_api::session::SetupReadinessUiState>>(start)
            .unwrap())
        .retained
        .as_ref()
        .unwrap()
        .pending
    );
    setup
        .app
        .world_mut()
        .entity_mut(setup.session)
        .remove::<crate::SetupPending>();
    setup.app.update();
    assert!(
        !(setup
            .app
            .world()
            .get::<vmux_ecs::UiState<vmux_api::session::SetupReadinessUiState>>(start)
            .unwrap())
        .retained
        .as_ref()
        .unwrap()
        .pending
    );
    setup.app.world_mut().trigger(vmux_ecs::UiEvent {
        page: setup.view,
        payload: crate::onboarding::ChatCancelSetup,
    });
    setup.app.world_mut().flush();
    setup.app.update();
    assert!(
        (setup
            .app
            .world()
            .get::<vmux_ecs::UiState<vmux_api::session::SetupReadinessUiState>>(start)
            .unwrap())
        .retained
        .as_ref()
        .unwrap()
        .pending
    );
}

#[test]
fn prewarmed_setup_pages_receive_state_without_binding_a_session() {
    let mut setup = Setup::new();
    let parent = setup.app.world_mut().spawn_empty().id();
    let warm = setup
        .app
        .world_mut()
        .spawn((
            vmux_ecs::page::HostsPage,
            vmux_ecs::page::PrewarmedPage,
            ChildOf(parent),
            vmux_ecs::PageMetadata {
                url: crate::Route::Setup.url("vmux"),
                ..Default::default()
            },
        ))
        .id();
    setup.app.update();
    assert!(
        setup
            .app
            .world()
            .get::<vmux_ecs::EntityTarget<crate::Session>>(parent)
            .is_none()
    );
    assert!(
        setup
            .app
            .world()
            .get::<super::super::SessionView>(warm)
            .is_none()
    );
    assert!(
        setup
            .app
            .world()
            .get::<vmux_ecs::UiState<OnboardingUiState>>(warm)
            .is_some()
    );
}

#[test]
fn prewarmed_setup_pages_cannot_choose_an_agent() {
    let mut app = App::new();
    app.add_plugins(OnboardingPlugin);
    app.update();
    let owner = app
        .world_mut()
        .query_filtered::<Entity, With<Draft>>()
        .single(app.world())
        .unwrap();
    app.world_mut()
        .get_mut::<Catalog>(owner)
        .unwrap()
        .0
        .push(AgentOption {
            id: "mistral-vibe".into(),
            ..Default::default()
        });
    let parent = app.world_mut().spawn_empty().id();
    let warm = app
        .world_mut()
        .spawn((SetupView, vmux_ecs::page::PrewarmedPage, ChildOf(parent)))
        .id();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: warm,
        payload: OnboardingConnect {
            agent_id: "mistral-vibe".into(),
        },
    });
    app.world_mut().flush();
    let draft = app.world().get::<Draft>(owner).unwrap();
    assert!(!draft.setup_started);
    assert!(draft.agent_id.is_empty());
    assert_eq!(app.world().resource::<Messages<StartRequest>>().len(), 0);
}

#[test]
fn stopping_setup_keeps_its_explicit_conversation_and_retry_target() {
    let mut setup = Setup::new();
    setup.app.world_mut().trigger(vmux_ecs::UiEvent {
        page: setup.view,
        payload: crate::onboarding::ChatCancelSetup,
    });
    setup.app.update();
    assert!(setup.app.world().get::<Draft>(setup.owner).unwrap().paused);
    assert_eq!(
        vmux_ecs::EntityTargetOps(
            *setup
                .app
                .world()
                .get::<vmux_ecs::EntityTarget<crate::Session>>(setup.stack)
                .unwrap()
        )
        .entity(),
        setup.session
    );
    assert!(
        setup
            .app
            .world()
            .get::<super::super::SessionView>(setup.view)
            .is_some()
    );
    let state = setup
        .app
        .world()
        .get::<vmux_ecs::UiState<OnboardingUiState>>(setup.view)
        .unwrap()
        .retained
        .as_ref()
        .unwrap();
    assert_eq!(state.session_id, "setup-session");
}

#[test]
fn choosing_another_agent_returns_to_selection_without_rebinding_the_paused_session() {
    let mut setup = Setup::new();
    setup.app.world_mut().trigger(vmux_ecs::UiEvent {
        page: setup.view,
        payload: OnboardingChooseAgent,
    });
    setup.app.update();
    assert!(setup.app.world().get::<Draft>(setup.owner).unwrap().paused);
    assert!(
        setup
            .app
            .world()
            .get::<vmux_ecs::EntityTarget<crate::Session>>(setup.stack)
            .is_none()
    );
    assert!(
        setup
            .app
            .world()
            .get::<super::super::SessionView>(setup.view)
            .is_none()
    );
    setup.app.update();
    let state = setup
        .app
        .world()
        .get::<vmux_ecs::UiState<OnboardingUiState>>(setup.view)
        .unwrap()
        .retained
        .as_ref()
        .unwrap();
    assert!(state.session_id.is_empty());
    assert!(!state.starting);
    setup.app.update();
    assert!(
        setup
            .app
            .world()
            .get::<vmux_ecs::EntityTarget<crate::Session>>(setup.stack)
            .is_none()
    );
}

#[test]
fn a_ready_saved_setup_is_bound_before_its_url_becomes_a_work_session() {
    let mut setup = Setup::new();
    let other = setup
        .app
        .world_mut()
        .spawn((
            crate::Session,
            crate::SessionId("other".into()),
            crate::AgentId("other".into()),
        ))
        .id();
    setup
        .app
        .world_mut()
        .entity_mut(setup.stack)
        .insert(vmux_ecs::EntityTarget::<crate::Session>::new(other))
        .remove::<SetupTarget>();
    setup
        .app
        .world_mut()
        .entity_mut(setup.session)
        .remove::<crate::SetupPending>()
        .insert((
            crate::RunState::Idle,
            vmux_ecs::ProcessAnchor(vmux_ecs::ProcessId::default()),
        ));
    setup.app.update();
    assert_eq!(
        setup
            .app
            .world()
            .get::<vmux_ecs::PageMetadata>(setup.view)
            .unwrap()
            .url,
        crate::Route::Setup.url("vmux")
    );
    assert_eq!(
        vmux_ecs::EntityTargetOps(
            *setup
                .app
                .world()
                .get::<vmux_ecs::EntityTarget<crate::Session>>(setup.stack)
                .unwrap()
        )
        .entity(),
        setup.session
    );
    assert!(
        setup
            .app
            .world()
            .get::<super::super::SessionView>(setup.view)
            .is_none()
    );
    setup
        .app
        .world_mut()
        .entity_mut(setup.view)
        .insert(super::super::SessionView);
    setup.app.update();
    assert_eq!(
        setup
            .app
            .world()
            .get::<vmux_ecs::PageMetadata>(setup.view)
            .unwrap()
            .url,
        "vmux://sessions/setup-session"
    );
    setup.app.update();
    assert!(setup.app.world().get::<SetupView>(setup.view).is_none());
}

#[test]
fn setup_route_claims_reused_views_without_manager_authority() {
    let mut app = App::new();
    app.add_plugins(OnboardingPlugin);
    let stack = app.world_mut().spawn_empty().id();
    let view = app
        .world_mut()
        .spawn((
            vmux_ecs::page::HostsPage,
            ChildOf(stack),
            vmux_ecs::PageMetadata {
                url: crate::Route::Setup.url("vmux"),
                title: "Sessions".into(),
                ..Default::default()
            },
        ))
        .id();
    app.update();

    assert!(app.world().get::<SetupView>(view).is_some());
    assert!(
        app.world()
            .get::<super::super::SessionManagerView>(view)
            .is_none()
    );
    assert_eq!(
        app.world()
            .get::<vmux_ecs::PageMetadata>(view)
            .unwrap()
            .title,
        vmux_ui::i18n::translate("onboarding-setup")
    );

    app.world_mut()
        .entity_mut(view)
        .insert(vmux_ecs::PageMetadata {
            url: crate::Route::Manager.url("vmux"),
            ..Default::default()
        });
    app.update();
    assert!(app.world().get::<SetupView>(view).is_none());
}

#[test]
fn existing_workspace_preserves_launcher_and_unfinished_setup_resumes_after_restart() {
    for (store_present, resume, expected) in [(true, false, 0), (true, true, 0), (false, false, 0)]
    {
        let mut app = App::new();
        app.add_plugins(OnboardingPlugin);
        app.update();
        if resume {
            let directory = TestTempDir::new("vmux-session-onboarding").unwrap();
            let path = directory.path().join("onboarding.json");
            save_draft(
                &Draft {
                    setup_started: true,
                    ..Default::default()
                },
                &path,
            )
            .unwrap();
            let owner = app
                .world_mut()
                .query_filtered::<Entity, With<Draft>>()
                .single(app.world())
                .unwrap();
            app.world_mut().entity_mut(owner).insert(load_draft(&path));
        }
        app.world_mut()
            .spawn(vmux_contract::store::WorkspaceRestore {
                complete: true,
                store_present,
            });
        let stack = app
            .world_mut()
            .spawn((
                vmux_contract::PageNavigation(vmux_ecs::PageOpenId::new()),
                vmux_ecs::PageMetadata {
                    url: "vmux://start/".into(),
                    ..Default::default()
                },
            ))
            .id();
        app.world_mut().spawn((
            vmux_ecs::page::HostsPage,
            vmux_ecs::PageMetadata {
                url: "vmux://start/".into(),
                ..Default::default()
            },
            ChildOf(stack),
        ));
        app.update();
        let opens: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<vmux_ecs::PageOpenRequest>>()
            .drain()
            .collect();
        assert_eq!(opens.len(), expected);
        if let Some(open) = opens.first() {
            assert_eq!(open.url, "vmux://start/onboarding/agent");
        }
    }
}

#[test]
fn first_launch_stays_on_start_until_explicit_setup_and_later_tabs_keep_the_launcher() {
    let mut app = App::new();
    app.add_plugins(OnboardingPlugin);
    let restore = app
        .world_mut()
        .spawn(vmux_contract::store::WorkspaceRestore::default())
        .id();
    let stack = app
        .world_mut()
        .spawn((
            vmux_contract::PageNavigation(vmux_ecs::PageOpenId::new()),
            vmux_ecs::PageMetadata {
                url: "vmux://start/".into(),
                ..Default::default()
            },
        ))
        .id();
    let warm = app.world_mut().spawn_empty().id();
    for parent in [stack, warm] {
        app.world_mut().spawn((
            vmux_ecs::PageMetadata {
                url: "vmux://start/".into(),
                ..Default::default()
            },
            vmux_ecs::page::HostsPage,
            ChildOf(parent),
        ));
    }
    app.update();
    assert_eq!(
        app.world()
            .resource::<Messages<vmux_ecs::PageOpenRequest>>()
            .len(),
        0
    );
    app.world_mut()
        .get_mut::<vmux_contract::store::WorkspaceRestore>(restore)
        .unwrap()
        .complete = true;
    app.update();
    let opens: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<vmux_ecs::PageOpenRequest>>()
        .drain()
        .collect();
    assert!(opens.is_empty());
    let later = app
        .world_mut()
        .spawn((
            vmux_contract::PageNavigation(vmux_ecs::PageOpenId::new()),
            vmux_ecs::PageMetadata {
                url: "vmux://start/".into(),
                ..Default::default()
            },
        ))
        .id();
    app.world_mut().spawn((
        vmux_ecs::PageMetadata {
            url: "vmux://start/".into(),
            ..Default::default()
        },
        vmux_ecs::page::HostsPage,
        ChildOf(later),
    ));
    app.update();
    assert_eq!(
        app.world()
            .resource::<Messages<vmux_ecs::PageOpenRequest>>()
            .len(),
        0
    );
}

#[test]
fn readiness_shortcut_requires_an_attached_runtime() {
    for attached in [false, true] {
        let mut app = App::new();
        app.add_plugins(OnboardingPlugin);
        let session = app
            .world_mut()
            .spawn((
                crate::Session,
                crate::SessionId("existing".into()),
                crate::AgentId("agent".into()),
                crate::RunState::Idle,
            ))
            .id();
        if attached {
            app.world_mut()
                .entity_mut(session)
                .insert(vmux_ecs::ProcessAnchor(vmux_ecs::ProcessId::default()));
        }
        let stack = app
            .world_mut()
            .spawn((
                vmux_contract::PageNavigation(vmux_ecs::PageOpenId::new()),
                vmux_ecs::PageMetadata {
                    url: "vmux://start/".into(),
                    ..Default::default()
                },
            ))
            .id();
        app.world_mut().spawn((
            vmux_ecs::PageMetadata {
                url: "vmux://start/".into(),
                ..Default::default()
            },
            vmux_ecs::page::HostsPage,
            ChildOf(stack),
        ));
        app.update();
        let opens: Vec<_> = app
            .world_mut()
            .resource_mut::<Messages<vmux_ecs::PageOpenRequest>>()
            .drain()
            .collect();
        if attached {
            assert_eq!(opens.len(), 1);
            assert_eq!(opens[0].url, "vmux://sessions/existing");
        } else {
            assert!(opens.is_empty());
        }
    }
}

#[test]
fn agent_selection_starts_once_without_task_or_project_input() {
    let directory = TestTempDir::new("vmux-session-onboarding").unwrap();
    let mut app = App::new();
    app.add_plugins(OnboardingPlugin);
    app.world_mut().spawn(ProjectsRoot(
        ProjectsDirectory::ensure_at(directory.path().to_path_buf()).unwrap(),
    ));
    app.update();
    let stack = app
        .world_mut()
        .spawn((
            vmux_contract::PendingPrompt("Build something new".into()),
            vmux_contract::PendingPromptAttachments::default(),
        ))
        .id();
    let view = app.world_mut().spawn((SetupView, ChildOf(stack))).id();
    let unrelated = app.world_mut().spawn_empty().id();
    app.world_mut()
        .write_message(ProvidersChanged(vec![AgentOption {
            id: "agent".into(),
            name: "Agent".into(),
            ..Default::default()
        }]));
    app.update();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: unrelated,
        payload: OnboardingConnect {
            agent_id: "agent".into(),
        },
    });
    app.world_mut().flush();
    assert_eq!(app.world().resource::<Messages<StartRequest>>().len(), 0);
    app.world_mut()
        .get_mut::<crate::onboarding::KeyPending>(view)
        .unwrap()
        .0 = true;
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: view,
        payload: OnboardingConnect {
            agent_id: "agent".into(),
        },
    });
    app.world_mut().flush();
    assert_eq!(app.world().resource::<Messages<StartRequest>>().len(), 0);
    app.world_mut()
        .get_mut::<crate::onboarding::KeyPending>(view)
        .unwrap()
        .0 = false;
    for _ in 0..2 {
        app.world_mut().trigger(vmux_ecs::UiEvent {
            page: view,
            payload: OnboardingConnect {
                agent_id: "agent".into(),
            },
        });
    }
    app.world_mut().flush();
    assert_eq!(app.world().resource::<Messages<StartRequest>>().len(), 1);
    assert!(
        app.world()
            .get::<vmux_contract::PendingPrompt>(stack)
            .is_none()
    );
    assert!(
        app.world()
            .get::<vmux_contract::PendingPromptAttachments>(stack)
            .is_none()
    );
}

#[test]
fn saved_setup_reopens_its_session_without_creating_a_duplicate() {
    let directory = TestTempDir::new("vmux-session-onboarding").unwrap();
    let path = directory.path().join("onboarding.json");
    save_draft(
        &Draft {
            agent_id: "agent".into(),
            session_id: "saved".into(),
            ..Default::default()
        },
        &path,
    )
    .unwrap();
    let restored = load_draft(&path);
    let mut app = App::new();
    app.add_plugins(OnboardingPlugin);
    app.update();
    let owner = app
        .world_mut()
        .query_filtered::<Entity, With<Draft>>()
        .single(app.world())
        .unwrap();
    app.world_mut().entity_mut(owner).insert(restored);
    app.world_mut().spawn((
        crate::Session,
        crate::SessionId("saved".into()),
        crate::AgentId("agent".into()),
    ));
    app.world_mut()
        .write_message(ProvidersChanged(vec![AgentOption {
            id: "agent".into(),
            ..Default::default()
        }]));
    app.update();
    let stack = app.world_mut().spawn_empty().id();
    let view = app.world_mut().spawn((SetupView, ChildOf(stack))).id();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: view,
        payload: OnboardingConnect {
            agent_id: "agent".into(),
        },
    });
    app.world_mut().flush();
    assert_eq!(app.world().resource::<Messages<StartRequest>>().len(), 0);
    let opens: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<vmux_ecs::PageOpenRequest>>()
        .drain()
        .collect();
    assert_eq!(opens.len(), 1);
    assert_eq!(opens[0].url, crate::Route::Setup.url("vmux"));
}

#[test]
fn task_first_records_keep_the_agent_but_do_not_resume_the_work_session() {
    let directory = TestTempDir::new("vmux-session-onboarding").unwrap();
    let path = directory.path().join("onboarding.json");
    std::fs::write(&path, r#"{"agent_id":"agent","session_id":"old-work","text":"Build something new","step":"Workspace"}"#).unwrap();
    let migrated = load_draft(&path);
    assert_eq!(migrated.agent_id, "agent");
    assert!(migrated.session_id.is_empty());
    save_draft(&migrated, &path).unwrap();
    let stored: serde_json::Value = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    assert!(stored.get("text").is_none());
    assert!(stored.get("cwd").is_none());
    assert!(stored.get("step").is_none());
}

#[test]
fn cancellation_keeps_start_and_preserves_the_session_for_explicit_retry() {
    let mut app = App::new();
    app.add_plugins(OnboardingPlugin);
    app.update();
    let owner = app
        .world_mut()
        .query_filtered::<Entity, With<Draft>>()
        .single(app.world())
        .unwrap();
    app.world_mut().entity_mut(owner).insert(Draft {
        agent_id: "agent".into(),
        session_id: "saved".into(),
        ..Default::default()
    });
    let session = app
        .world_mut()
        .spawn((
            crate::Session,
            crate::SessionId("saved".into()),
            crate::AgentId("agent".into()),
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            vmux_ecs::EntityTarget::<crate::Session>::new(session),
            vmux_contract::PageNavigation(vmux_ecs::PageOpenId::new()),
            vmux_ecs::PageMetadata {
                url: "vmux://start/".into(),
                ..Default::default()
            },
        ))
        .id();
    let view = app
        .world_mut()
        .spawn((
            ChildOf(stack),
            vmux_ecs::page::HostsPage,
            vmux_ecs::PageMetadata {
                url: "vmux://start/".into(),
                ..Default::default()
            },
        ))
        .id();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: view,
        payload: crate::onboarding::ChatCancelSetup,
    });
    app.world_mut()
        .write_message(ProvidersChanged(vec![AgentOption {
            id: "agent".into(),
            ..Default::default()
        }]));
    app.update();
    let opens: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<vmux_ecs::PageOpenRequest>>()
        .drain()
        .collect();
    assert!(opens.is_empty());
    app.world_mut().entity_mut(view).insert(SetupView);
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: view,
        payload: OnboardingConnect {
            agent_id: "agent".into(),
        },
    });
    app.world_mut().flush();
    assert_eq!(app.world().resource::<Messages<StartRequest>>().len(), 0);
    let opens: Vec<_> = app
        .world_mut()
        .resource_mut::<Messages<vmux_ecs::PageOpenRequest>>()
        .drain()
        .collect();
    assert_eq!(opens.len(), 1);
    assert_eq!(opens[0].url, crate::Route::Setup.url("vmux"));
}
