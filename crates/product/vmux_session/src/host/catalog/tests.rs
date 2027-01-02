use super::*;
use vmux_api::session::{AgentManagerRoute, SessionRouteUrl};
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_ecs::page::HostsPage;
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{EntityTarget, PageTransition};
use vmux_manifest::command::CommandBarWorkDirectory;
use vmux_session::{AgentId, ProviderSessionId, Session};
use vmux_test::{Driver, TempDir, TestCorePlugins};

#[test]
fn removing_manager_authority_revokes_catalog_state_without_navigation() {
    let mut app = App::new();
    app.add_plugins(CascadeRemovePlugin::<
        SessionManagerView,
        SessionCatalogUiStateComponent,
    >::default());
    let view = app
        .world_mut()
        .spawn((
            SessionManagerView,
            SessionScopeView(PathBuf::from("/tmp/project")),
        ))
        .id();
    app.world_mut()
        .entity_mut(view)
        .remove::<SessionManagerView>();
    app.world_mut().flush();
    assert!(
        app.world()
            .get::<SessionCatalogUiStateComponent>(view)
            .is_none()
    );
    assert!(app.world().get::<SessionScopeView>(view).is_some());
}

#[test]
fn selecting_another_session_requests_the_full_open_lifecycle_in_the_current_stack() {
    let mut app = App::new();
    app.add_plugins((
        TestCorePlugins,
        AgentRequestDispatchPlugin,
        vmux_manifest::RegistryPlugin,
        crate::SessionHostPlugin,
        CatalogPlugin,
    ))
    .add_message::<PageOpenRequest>();
    let old_session = app
        .world_mut()
        .spawn((Session, SessionId("old".into())))
        .id();
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(old_session))
        .id();
    let view = app.world_mut().spawn((SessionView, ChildOf(stack))).id();
    app.world_mut().spawn((
        Session,
        SessionId("new".into()),
        vmux_ecs::Cwd(PathBuf::from("/projects/vmux")),
    ));
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: view,
        payload: SessionsOpen { id: "new".into() },
    });
    app.world_mut().flush();
    let opens = Driver(&mut app).drain_messages::<PageOpenRequest>();
    assert_eq!(opens.len(), 1);
    assert_eq!(
        opens[0].url,
        String::from(SessionRouteUrl(
            &Route::Session(SessionId("new".into())),
            "vmux"
        ))
    );
    assert!(matches!(opens[0].target, PageOpenTarget::Stack(parent) if parent == stack));
}

#[derive(Resource, Default)]
struct Published {
    catalogs: Vec<Entity>,
    details: Vec<Entity>,
    scopes: Vec<(Entity, Vec<String>)>,
}

impl Published {
    fn record(trigger: On<UiStateWrite<SessionCatalogUiState>>, mut published: ResMut<Published>) {
        if trigger.event().update.catalog.is_some() {
            published.catalogs.push(trigger.event().webview);
        }
    }

    fn record_detail(
        trigger: On<UiStateWrite<SessionDetailUiState>>,
        mut published: ResMut<Published>,
    ) {
        published.details.push(trigger.event().webview);
    }

    fn record_scope(
        trigger: On<UiStateWrite<SessionScopeUiState>>,
        mut published: ResMut<Published>,
    ) {
        let state = <SessionScopeUiState as vmux_api::UiState>::from_updates(
            None,
            vec![trigger.event().update.clone()],
        );
        published.scopes.push((
            trigger.event().webview,
            state
                .sessions
                .into_iter()
                .map(|session| session.id)
                .collect(),
        ));
    }
}

#[test]
fn create_requests_a_session_and_opens_its_canonical_route() {
    let mut app = App::new();
    app.add_message::<CreateRequest>()
        .add_message::<PageOpenRequest>()
        .add_observer(create)
        .add_observer(open_created);
    app.world_mut().spawn(PendingOpens::default());
    let stack = app.world_mut().spawn_empty().id();
    let webview = app
        .world_mut()
        .spawn((ChildOf(stack), SessionManagerView))
        .id();
    let cwd = env::current_dir().unwrap().canonicalize().unwrap();

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: SessionsCreate {
            name: "Task".into(),
            description: "Description".into(),
            cwd: cwd.to_string_lossy().into_owned(),
        },
    });

    let created = app
        .world_mut()
        .resource_mut::<Messages<CreateRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].cwd, cwd);
    let id = created[0].id.clone();
    assert!(!id.0.is_empty());
    let session = app.world_mut().spawn_empty().id();
    app.world_mut().trigger(Created {
        entity: session,
        id: id.clone(),
    });
    let opened = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(opened.len(), 1);
    assert_eq!(
        opened[0].url,
        String::from(SessionRouteUrl(&Route::Session(id), "vmux"))
    );
    assert!(matches!(
        opened[0].target,
        PageOpenTarget::Stack(entity) if entity == stack
    ));
}

#[test]
fn session_view_cannot_create_sessions() {
    let mut app = App::new();
    app.add_message::<CreateRequest>().add_observer(create);
    app.world_mut().spawn(PendingOpens::default());
    let webview = app
        .world_mut()
        .spawn(super::super::session::SessionView)
        .id();

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: SessionsCreate {
            name: "Task".into(),
            description: String::new(),
            cwd: String::new(),
        },
    });

    assert!(
        app.world_mut()
            .resource_mut::<Messages<CreateRequest>>()
            .drain()
            .next()
            .is_none()
    );
}

#[test]
fn stage_changes_use_the_canonical_target_instead_of_client_identity_fields() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        crate::DomainPlugin,
        CatalogPlugin,
    ));
    let directory = TempDir::new("vmux-session-catalog").unwrap();
    let profile = vmux_profile::Profile::from("stage-fixture");
    app.world_mut().spawn((
        vmux_profile::ActiveProfile(profile.clone()),
        Name::new("Fixture"),
        vmux_profile::ProfileDirectories(vmux_profile::Paths::from((
            profile,
            directory.path().to_path_buf(),
        ))),
    ));
    let source = app
        .world_mut()
        .spawn((
            crate::provider::Source,
            crate::provider::Origin::Native,
            crate::provider::Capability::Pending,
            crate::provider::Generation(1),
            AgentId("codex".into()),
        ))
        .id();
    let operation = app
        .world_mut()
        .spawn((
            crate::provider::Read {
                generation: 1,
                wire_id: 0,
            },
            ChildOf(source),
            vmux_ecs::OperationBundle::try_new("provider catalog")
                .unwrap()
                .running(),
        ))
        .id();
    app.world_mut()
        .entity_mut(source)
        .insert(EntityTarget::<crate::provider::Read>::new(operation));
    app.world_mut().write_message(crate::provider::Received {
        operation,
        supported: true,
        result: Ok(vec![crate::ProviderSession {
            kind: "acp:codex".into(),
            sid: "inside".into(),
            name: "Target".into(),
            cwd: "/projects/vmux/task".into(),
            ..Default::default()
        }]),
    });
    app.update();
    let view = app
        .world_mut()
        .spawn(SessionScopeView(PathBuf::from("/projects/vmux")))
        .id();
    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: view,
        payload: SessionsStageChange {
            id: "acp:codex:inside".into(),
            kind: "acp:codex".into(),
            sid: "outside".into(),
            stage: "done".into(),
        },
    });
    app.update();
    let stages = app
        .world_mut()
        .query_filtered::<(&ProviderSessionId, &crate::Stage), With<crate::ProviderStage>>()
        .iter(app.world())
        .map(|(id, stage)| (id.0.clone(), stage.0.0.clone()))
        .collect::<Vec<_>>();
    assert_eq!(stages, vec![("inside".into(), "done".into())]);
}

#[test]
fn manager_creation_uses_the_requested_agent() {
    let mut app = App::new();
    app.add_message::<CreateRequest>().add_observer(create);
    app.world_mut().spawn(PendingOpens::default());
    let stack = app.world_mut().spawn_empty().id();
    let webview = app
        .world_mut()
        .spawn((
            SessionManagerView,
            ChildOf(stack),
            PageMetadata {
                url: String::from(AgentManagerRoute {
                    scheme: "vmux",
                    agent: "codex",
                }),
                title: String::new(),
                icon: Default::default(),
                bg_color: None,
            },
        ))
        .id();
    let cwd = env::current_dir().unwrap();

    app.world_mut().trigger(vmux_ecs::UiEvent {
        page: webview,
        payload: SessionsCreate {
            name: "Task".into(),
            description: String::new(),
            cwd: cwd.to_string_lossy().into_owned(),
        },
    });

    let created = app
        .world_mut()
        .resource_mut::<Messages<CreateRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(created[0].agent, Some(AgentId("codex".into())));
}

#[test]
fn page_ready_limits_full_catalog_to_manager_views() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::UiIpcPlugin,
        AgentRequestDispatchPlugin,
        vmux_manifest::RegistryPlugin,
        vmux_ecs::OperationPlugin,
        crate::SessionHostPlugin,
        CatalogPlugin,
    ))
    .init_resource::<Published>()
    .add_observer(Published::record)
    .add_observer(Published::record_detail);
    let manager = app.world_mut().spawn(SessionManagerView).id();
    let session = app
        .world_mut()
        .spawn((
            super::super::session::SessionView,
            PageMetadata {
                url: String::from(SessionRouteUrl(
                    &Route::Session(SessionId("session-1".into())),
                    "vmux",
                )),
                ..Default::default()
            },
        ))
        .id();

    app.world_mut()
        .trigger(vmux_ecs::UiPageReady { page: session });
    app.world_mut()
        .trigger(vmux_ecs::UiPageReady { page: manager });
    app.world_mut().flush();

    let published = app.world().resource::<Published>();
    assert_eq!(published.catalogs, vec![manager]);
    assert_eq!(published.details, vec![session]);
}

#[test]
fn transitioning_manager_route_gains_ownership_before_activation() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::UiIpcPlugin,
        AgentRequestDispatchPlugin,
        vmux_manifest::RegistryPlugin,
        vmux_ecs::OperationPlugin,
        crate::SessionHostPlugin,
        CatalogPlugin,
    ));
    let session = app.world_mut().spawn_empty().id();
    let stack = app
        .world_mut()
        .spawn((
            PageMetadata {
                url: String::from(SessionRouteUrl(&Route::Manager, "vmux")),
                ..Default::default()
            },
            EntityTarget::<Session>::new(session),
            CommandBarWorkDirectory("/tmp/project".into()),
        ))
        .id();
    let webview = app
        .world_mut()
        .spawn((
            HostsPage,
            PageTransition,
            PageMetadata {
                url: String::from(SessionRouteUrl(&Route::Manager, "vmux")),
                ..Default::default()
            },
            ChildOf(stack),
        ))
        .id();

    app.update();

    assert!(app.world().entity(webview).contains::<SessionManagerView>());
    assert!(app.world().get::<EntityTarget<Session>>(stack).is_none());
    assert!(app.world().get::<CommandBarWorkDirectory>(stack).is_none());

    app.world_mut().entity_mut(webview).insert(PageMetadata {
        url: String::from(SessionRouteUrl(
            &Route::Session(SessionId("session-1".into())),
            "vmux",
        )),
        ..Default::default()
    });
    app.update();

    let entity = app.world().entity(webview);
    assert!(!entity.contains::<SessionManagerView>());
    assert!(!entity.contains::<SessionCatalogView>());
    assert!(!entity.contains::<SessionCatalogUiStateComponent>());
}

#[test]
fn leaving_manager_drops_global_authority_before_the_new_page_paints() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::UiIpcPlugin,
        AgentRequestDispatchPlugin,
        vmux_manifest::RegistryPlugin,
        vmux_ecs::OperationPlugin,
        crate::SessionHostPlugin,
        CatalogPlugin,
    ));
    let session = app.world_mut().spawn_empty().id();
    let stack = app
        .world_mut()
        .spawn((
            PageMetadata {
                url: String::from(SessionRouteUrl(
                    &Route::Session(SessionId("session-1".into())),
                    "vmux",
                )),
                ..Default::default()
            },
            EntityTarget::<Session>::new(session),
        ))
        .id();
    let webview = app
        .world_mut()
        .spawn((
            HostsPage,
            SessionManagerView,
            PageTransition,
            PageMetadata {
                url: String::from(SessionRouteUrl(&Route::Manager, "vmux")),
                ..Default::default()
            },
            ChildOf(stack),
        ))
        .id();

    app.update();

    let entity = app.world().entity(webview);
    assert!(!entity.contains::<SessionManagerView>());
    assert!(!entity.contains::<SessionCatalogView>());
    assert!(app.world().get::<EntityTarget<Session>>(stack).is_some());
}

#[test]
fn hidden_prewarm_manager_route_stays_unclaimed() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::UiIpcPlugin,
        AgentRequestDispatchPlugin,
        vmux_manifest::RegistryPlugin,
        vmux_ecs::OperationPlugin,
        crate::SessionHostPlugin,
        CatalogPlugin,
    ));
    let webview = app
        .world_mut()
        .spawn((
            HostsPage,
            PageMetadata {
                url: String::from(SessionRouteUrl(&Route::Manager, "vmux")),
                ..Default::default()
            },
        ))
        .id();

    app.update();

    let entity = app.world().entity(webview);
    assert!(!entity.contains::<SessionManagerView>());
    assert!(!entity.contains::<SessionCatalogView>());
    assert!(!entity.contains::<SessionCatalogUiStateComponent>());
}

#[test]
fn leaving_session_route_removes_detail_projection() {
    let mut app = App::new();
    app.add_systems(Update, cleanup_inactive_views);
    let webview = app
        .world_mut()
        .spawn((
            super::super::session::SessionView,
            SessionDetailView,
            PageMetadata {
                url: String::from(SessionRouteUrl(
                    &Route::Session(SessionId("session-1".into())),
                    "vmux",
                )),
                ..Default::default()
            },
        ))
        .id();
    app.update();

    app.world_mut()
        .entity_mut(webview)
        .remove::<super::super::session::SessionView>()
        .insert(PageMetadata {
            url: "git://".into(),
            ..Default::default()
        });
    app.update();

    let entity = app.world().entity(webview);
    assert!(!entity.contains::<SessionDetailView>());
    assert!(!entity.contains::<SessionDetailUiStateComponent>());
    assert!(!entity.contains::<SessionCatalogView>());
}

#[test]
fn explicit_scope_projection_excludes_unrelated_sessions() {
    let mut fixture = super::super::manager_fixture::ManagerFixture::new();
    let root = fixture.directory.path().join("projects/vmux");
    let other_root = fixture.directory.path().join("projects/other");
    for (id, cwd) in [("vmux", &root), ("other", &other_root)] {
        let entity = fixture.session(id, id, vmux_ecs::UnixMillis::now().0);
        fixture
            .app
            .world_mut()
            .entity_mut(entity)
            .insert(vmux_ecs::Cwd(cwd.clone()));
    }
    fixture.app.update();
    let app = &mut fixture.app;
    app.init_resource::<Published>()
        .add_observer(Published::record_scope);
    let index = app.world_mut().spawn_empty().id();
    let detail = app.world_mut().spawn_empty().id();

    app.world_mut().trigger(ScopeProjectionRequest {
        webview: detail,
        cwd: Some(root),
    });

    app.world_mut()
        .trigger(vmux_ecs::UiPageReady { page: index });
    app.world_mut()
        .trigger(vmux_ecs::UiPageReady { page: detail });
    app.world_mut().flush();

    assert_eq!(
        app.world().resource::<Published>().scopes,
        vec![(detail, vec!["vmux".into()])]
    );
    assert!(!app.world().entity(index).contains::<SessionScopeView>());
}

#[test]
fn directory_picker_starts_at_the_nearest_existing_directory() {
    let cwd = env::current_dir().unwrap().canonicalize().unwrap();
    let missing = cwd.join("missing/session/project");
    let requested = missing.to_string_lossy();

    assert_eq!(
        PathBuf::from(DirectoryPicker {
            requested: &requested,
            projects: None,
        }),
        cwd
    );
}

#[test]
fn project_fallback_collapses_managed_worktrees_and_ignores_provider_storage() {
    assert_eq!(
        String::from(SessionProject {
            path: Path::new("/projects/vmux-cloud/.worktrees/vmx-226"),
            managed: true,
        }),
        "vmux-cloud"
    );
    assert_eq!(
        String::from(SessionProject {
            path: Path::new("/Users/example/.vibe"),
            managed: false,
        }),
        ""
    );
}

#[test]
fn project_url_preserves_the_managed_project_identity() {
    assert_eq!(
        String::from(ProjectUrl {
            root: Some(Path::new("/projects")),
            path: Path::new("/projects/github.com/vmux-ai/vmux cloud"),
        }),
        "vmux://projects/github.com/vmux-ai/vmux%20cloud"
    );
    let root = PathBuf::from(SessionProject {
        path: Path::new("/projects/vmux-cloud/.worktrees/vmx-226"),
        managed: true,
    });
    assert_eq!(
        String::from(ProjectUrl {
            root: Some(Path::new("/projects")),
            path: &root,
        }),
        "vmux://projects/vmux-cloud"
    );
}
