use vmux_api::session::SessionRouteUrl;
use vmux_contract::session::ProviderSessionTombstone;
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::time::TimePlugin;
use vmux_session::history::HistoryPlugin;
use vmux_session::provider::ProviderPlugin;

use super::*;

#[test]
fn retained_session_opens_after_its_provider_entry_disappears() {
    let cwd = tempfile::tempdir().unwrap();
    let mut fixture = ImportFixture::new(cwd.path().to_path_buf());
    let origin = fixture.origin();
    fixture.open(origin, None);
    fixture.app.update();
    let session = fixture.created.lock().unwrap()[0].0;
    let id = fixture
        .app
        .world()
        .get::<SessionId>(session)
        .unwrap()
        .clone();
    assert_eq!(fixture.pages().len(), 1);
    fixture.app.world_mut().despawn(fixture.entry);
    fixture
        .app
        .world_mut()
        .entity_mut(session)
        .insert(AgentId("codex-cli".into()));
    fixture.open(origin, None);
    let pages = fixture.pages();
    assert_eq!(pages.len(), 1);
    assert_eq!(
        pages[0].url,
        String::from(SessionRouteUrl(&Route::Session(id), "vmux"))
    );
    assert_eq!(fixture.created.lock().unwrap().len(), 1);
}

#[test]
fn provider_resume_opens_the_pending_session_before_materialization() {
    let cwd = tempfile::tempdir().unwrap();
    let mut fixture = ImportFixture::new(cwd.path().to_path_buf());
    let origin = fixture.origin();
    let stack = fixture.app.world().get::<ChildOf>(origin).unwrap().parent();
    fixture.open(origin, None);
    fixture.open(origin, None);
    fixture.app.update();
    let created = fixture.created.lock().unwrap().clone();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].1, 1);
    let session = created[0].0;
    assert_eq!(
        fixture.app.world().get::<AcpSessionId>(session),
        Some(&AcpSessionId("provider-session".into()))
    );
    let id = fixture
        .app
        .world()
        .get::<SessionId>(session)
        .unwrap()
        .clone();
    let pages = fixture.pages();
    assert_eq!(pages.len(), 1);
    assert_eq!(
        pages[0].url,
        String::from(SessionRouteUrl(&Route::Session(id), "vmux"))
    );
    assert!(matches!(pages[0].target, PageOpenTarget::Stack(entity) if entity == stack));
}

#[test]
fn provider_resume_defers_new_stack_navigation_until_materialization() {
    let cwd = tempfile::tempdir().unwrap();
    let mut fixture = ImportFixture::new(cwd.path().to_path_buf());
    let origin = fixture.origin();
    fixture.open(origin, Some(OpenTarget::InNewStack));
    fixture.app.update();
    let created = fixture.created.lock().unwrap().clone();
    assert_eq!(created.len(), 1);
    assert_eq!(created[0].1, 0);
    let id = fixture
        .app
        .world()
        .get::<SessionId>(created[0].0)
        .unwrap()
        .clone();
    let pages = fixture.pages();
    assert_eq!(pages.len(), 1);
    assert_eq!(
        pages[0].url,
        String::from(SessionRouteUrl(&Route::Session(id), "vmux"))
    );
    assert!(matches!(pages[0].target, PageOpenTarget::NewStack));
}

#[test]
fn repeated_import_uses_one_session_and_the_latest_destination() {
    let cwd = tempfile::tempdir().unwrap();
    let mut fixture = ImportFixture::new(cwd.path().to_path_buf());
    let first = fixture.origin();
    let latest = fixture.origin();
    let stack = fixture.app.world().get::<ChildOf>(latest).unwrap().parent();
    fixture.open(first, Some(OpenTarget::InNewStack));
    fixture.open(latest, Some(OpenTarget::InPlace));
    fixture.app.update();
    let created = fixture.created.lock().unwrap().clone();
    assert_eq!(created.len(), 1);
    let id = fixture
        .app
        .world()
        .get::<SessionId>(created[0].0)
        .unwrap()
        .clone();
    let pages = fixture.pages();
    assert_eq!(pages.len(), 1);
    assert_eq!(
        pages[0].url,
        String::from(SessionRouteUrl(&Route::Session(id), "vmux"))
    );
    assert!(matches!(pages[0].target, PageOpenTarget::Stack(entity) if entity == stack));
}

#[test]
fn a_removed_source_cannot_materialize_a_queued_import() {
    let cwd = tempfile::tempdir().unwrap();
    let mut fixture = ImportFixture::new(cwd.path().to_path_buf());
    let source = fixture
        .app
        .world()
        .get::<ChildOf>(fixture.entry)
        .unwrap()
        .parent();
    fixture
        .app
        .add_observer(move |_: On<Opening>, mut commands: Commands| {
            commands.entity(source).despawn();
        });
    let origin = fixture.origin();
    fixture.open(origin, None);
    fixture.app.update();
    assert!(fixture.created.lock().unwrap().is_empty());
    assert!(fixture.app.world().get_entity(source).is_err());
}

#[test]
fn provider_association_survives_a_changed_acp_resume_identity() {
    let mut fixture = CatalogFixture::new();
    fixture.receive(
        SourceKind::Codex,
        vec![ProviderSession {
            kind: "acp:codex".into(),
            sid: "source-session".into(),
            agent: "codex".into(),
            name: "Review pull request".into(),
            cwd: "/work/dashboard".into(),
            created_at: 100,
            ..Default::default()
        }],
    );
    let app = &mut fixture.app;
    let session = app
        .world_mut()
        .spawn((
            Session,
            AgentId("codex".into()),
            AcpSessionId("replacement-session".into()),
            Name::new("Review pull request"),
            vmux_ecs::Cwd(PathBuf::from("/work/dashboard")),
            CreatedAt(100),
        ))
        .id();

    app.update();

    assert_eq!(
        app.world().get::<ProviderKind>(session),
        Some(&ProviderKind("acp:codex".into()))
    );
    assert_eq!(
        app.world().get::<ProviderSessionId>(session),
        Some(&ProviderSessionId("source-session".into()))
    );
}

#[test]
fn acp_history_loading_waits_for_protocol_replay() {
    let dir = tempfile::tempdir().unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        bevy_time::TimePlugin,
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ProviderPlugin,
        HistoryPlugin,
    ))
    .add_message::<ServiceRequest>()
    .add_message::<SnapshotReceived>()
    .add_message::<ConversationAppendReceived>()
    .add_message::<ProviderArchiveWriteRequest>()
    .add_message::<ProviderArchiveCompleted>()
    .add_message::<ArchiveRequest>()
    .add_message::<AcpPackageChanged>()
    .add_message::<PageOpenRequest>()
    .add_message::<TabLayoutSpawnRequest>()
    .add_message::<CreateRequest>()
    .add_plugins(ExternalPlugin);
    let (_, receiver) = ChannelSender::unbounded();
    app.world_mut().spawn((
        SourcePaths {
            codex: dir.path().join("codex"),
            claude: dir.path().join("claude"),
            vibe: dir.path().join("vibe"),
        },
        Runtime {
            conversation_rx: receiver,
            pending_changes: SourceChanges::default(),
            watched: HashMap::new(),
            watches_dirty: false,
            sources: HashSet::new(),
            watch_codex_activity: false,
            manager: false,
            conversation_watch: None,
        },
    ));
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("canonical".into()),
            ProviderKind("acp:codex-acp".into()),
            ProviderSessionId("provider".into()),
            CreatedAt(0),
            Loading,
        ))
        .id();
    app.update();
    assert!(app.world().entity(session).contains::<Loading>());
    assert!(
        app.world_mut()
            .query::<&ConversationLoadRevision>()
            .iter(app.world())
            .next()
            .is_none()
    );
}

#[test]
fn provider_resume_reuses_the_canonical_session_after_resume_identity_changes() {
    let cwd = tempfile::tempdir().unwrap();
    let mut fixture = ImportFixture::new(cwd.path().to_path_buf());
    let create = CreateRequest {
        name: "Existing".into(),
        cwd: cwd.path().to_path_buf(),
        agent: Some(AgentId("codex".into())),
        ..Default::default()
    };
    let id = create.id.clone();
    fixture.app.world_mut().write_message(create);
    fixture.app.update();
    let session = fixture.created.lock().unwrap()[0].0;
    fixture.app.world_mut().entity_mut(session).insert((
        AcpSessionId("replacement-resume-session".into()),
        ProviderKind("acp:codex".into()),
        ProviderSessionId("provider-session".into()),
    ));
    fixture.created.lock().unwrap().clear();
    let origin = fixture.origin();
    fixture.open(origin, None);
    fixture.app.update();
    assert!(fixture.created.lock().unwrap().is_empty());
    let pages = fixture.pages();
    assert_eq!(pages.len(), 1);
    assert_eq!(
        pages[0].url,
        String::from(SessionRouteUrl(&Route::Session(id), "vmux"))
    );
}

#[test]
fn provider_resume_rejects_a_dismissed_session() {
    let cwd = tempfile::tempdir().unwrap();
    let mut fixture = ImportFixture::new(cwd.path().to_path_buf());
    fixture.app.world_mut().spawn((
        ProviderSessionTombstone,
        ProviderKind("acp:codex".into()),
        ProviderSessionId("provider-session".into()),
    ));
    fixture.app.update();
    let origin = fixture.origin();
    fixture.open(origin, None);
    fixture.app.update();
    assert!(fixture.created.lock().unwrap().is_empty());
    assert!(fixture.pages().is_empty());
}

#[test]
fn provider_resume_rejects_a_missing_working_directory() {
    let mut fixture = ImportFixture::new(PathBuf::from(
        "/vmux/provider/session/path/that/does/not/exist",
    ));
    let origin = fixture.origin();
    fixture.open(origin, None);
    fixture.app.update();
    assert!(fixture.created.lock().unwrap().is_empty());
    assert!(fixture.pages().is_empty());
}

#[test]
fn newer_provider_activity_requests_an_imported_conversation_refresh() {
    let mut fixture = CatalogFixture::new();
    fixture.receive(
        SourceKind::Codex,
        vec![ProviderSession {
            kind: "acp:codex".into(),
            sid: "provider-session".into(),
            created_at: 100,
            updated_at: 300,
            ..Default::default()
        }],
    );
    let app = &mut fixture.app;
    let stale = app
        .world_mut()
        .spawn((
            Session,
            SessionId::new("stale"),
            ProviderKind("acp:codex".into()),
            ProviderSessionId("provider-session".into()),
            vmux_ecs::LastActivatedAt(200),
            ConversationRevision(200),
        ))
        .id();
    let current = app
        .world_mut()
        .spawn((
            Session,
            SessionId::new("current"),
            ProviderKind("acp:codex".into()),
            ProviderSessionId("provider-session".into()),
            vmux_ecs::LastActivatedAt(300),
            ConversationRevision(300),
        ))
        .id();

    app.update();

    assert_eq!(
        app.world()
            .get::<ConversationRefreshRequested>(stale)
            .map(|requested| requested.0),
        Some(300)
    );
    assert!(
        app.world()
            .get::<ConversationRefreshRequested>(current)
            .is_none()
    );
    assert_eq!(
        app.world()
            .get::<vmux_ecs::LastActivatedAt>(stale)
            .unwrap()
            .0,
        300
    );
}

#[test]
fn rollout_activity_refreshes_an_imported_session_without_a_catalog_entry() {
    let mut app = App::new();
    app.add_message::<ProviderConversationChanged>()
        .add_systems(Update, request_changed_conversations);
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId::new("local-session"),
            ProviderKind("acp:codex-acp".into()),
            ProviderSessionId("provider-session".into()),
            vmux_ecs::LastActivatedAt(200),
            ConversationRevision(200),
        ))
        .id();
    app.world_mut()
        .resource_mut::<Messages<ProviderConversationChanged>>()
        .write(ProviderConversationChanged {
            session: ProviderSessionKey {
                kind: ProviderKind("acp:codex".into()),
                id: ProviderSessionId("provider-session".into()),
            },
            updated_at: 300,
        });

    app.update();

    assert_eq!(
        app.world()
            .get::<ConversationRefreshRequested>(session)
            .map(|requested| requested.0),
        Some(300)
    );
    assert_eq!(
        app.world()
            .get::<vmux_ecs::LastActivatedAt>(session)
            .unwrap()
            .0,
        300
    );
}

#[test]
fn durable_archive_overrides_win_until_the_provider_has_newer_state() {
    let mut fixture = CatalogFixture::new();
    fixture.receive(
        SourceKind::Codex,
        vec![
            ProviderSession {
                kind: "acp:codex".into(),
                sid: "locally-active".into(),
                archive: Some(ArchiveState::Archived(200)),
                ..Default::default()
            },
            ProviderSession {
                kind: "acp:codex".into(),
                sid: "locally-archived".into(),
                archive: Some(ArchiveState::Active(200)),
                ..Default::default()
            },
            ProviderSession {
                kind: "acp:codex".into(),
                sid: "provider-newer".into(),
                archive: Some(ArchiveState::Active(400)),
                ..Default::default()
            },
            ProviderSession {
                kind: "acp:codex".into(),
                sid: "session-newer".into(),
                archive: Some(ArchiveState::Archived(300)),
                ..Default::default()
            },
        ],
    );
    let app = &mut fixture.app;
    app.world_mut().spawn((
        ProviderArchive,
        ProviderKind("acp:codex".into()),
        ProviderSessionId("locally-active".into()),
        SourceUpdatedAt(300),
    ));
    app.world_mut().spawn((
        ProviderArchive,
        ProviderKind("acp:codex".into()),
        ProviderSessionId("locally-archived".into()),
        SourceUpdatedAt(300),
        ArchivedAt(300),
    ));
    app.world_mut().spawn((
        ProviderArchive,
        ProviderKind("acp:codex".into()),
        ProviderSessionId("provider-newer".into()),
        SourceUpdatedAt(300),
        ArchivedAt(300),
    ));
    app.world_mut().spawn((
        Session,
        SessionId::new("active-session"),
        ProviderKind("acp:codex".into()),
        ProviderSessionId("locally-active".into()),
        vmux_ecs::LastActivatedAt(0),
    ));
    app.world_mut().spawn((
        Session,
        SessionId::new("provider-newer-session"),
        ProviderKind("acp:codex".into()),
        ProviderSessionId("provider-newer".into()),
        vmux_ecs::LastActivatedAt(0),
        ArchivedAt(300),
    ));
    app.world_mut().spawn((
        Session,
        SessionId::new("archived-session"),
        ProviderKind("acp:codex".into()),
        ProviderSessionId("locally-archived".into()),
        vmux_ecs::LastActivatedAt(0),
    ));
    app.world_mut().spawn((
        Session,
        SessionId::new("session-newer"),
        ProviderKind("acp:codex".into()),
        ProviderSessionId("session-newer".into()),
        vmux_ecs::LastActivatedAt(0),
        ArchivedAt(400),
    ));

    app.update();

    let requests = app
        .world_mut()
        .resource_mut::<Messages<ArchiveRequest>>()
        .drain()
        .map(|request| (request.id.0, request.archived_at))
        .collect::<HashMap<_, _>>();
    assert_eq!(requests.len(), 2);
    assert_eq!(requests.get("archived-session"), Some(&Some(300)));
    assert_eq!(requests.get("provider-newer-session"), Some(&None));
}
