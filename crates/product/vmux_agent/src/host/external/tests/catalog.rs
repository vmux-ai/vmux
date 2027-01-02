use std::fs;
use std::io::Cursor;
use vmux_api::session::SessionRouteUrl;

use vmux_api::protocol::ClientMessage;
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::time::TimePlugin;
use vmux_manifest::settings::SettingsSection;
use vmux_session::provider::ProviderPlugin;

use super::*;

#[test]
fn queued_and_started_installed_catalogs_refuse_revoked_same_id_fallback_sources() {
    for (started, replace_profile) in [(false, false), (true, false), (false, true), (true, true)] {
        let mut fixture = QueuedCatalogFixture::new(started);
        fixture.app.update();
        if replace_profile {
            let paths = Paths::from((
                Profile::from("other"),
                fixture._directory.path().join("other"),
            ));
            fixture
                .app
                .world_mut()
                .get_mut::<ProfileDirectories>(fixture.profile)
                .unwrap()
                .0 = paths;
        } else {
            fixture
                .app
                .world_mut()
                .entity_mut(fixture.agent)
                .remove::<(Checked, InstalledAgent)>();
        }
        fixture.response();
        fixture.app.update();
        assert!(
            fixture.app.world().get_entity(fixture.source).is_ok(),
            "configured source identity must remain stable"
        );
        assert_eq!(
            fixture
                .app
                .world()
                .get::<vmux_ecs::OperationState>(fixture.read),
            Some(&vmux_ecs::OperationState::Canceled)
        );
        let requests = fixture.app.world().resource::<Messages<ServiceRequest>>();
        let mut reader = requests.get_cursor();
        let mut canceled = false;
        for request in reader.read(requests) {
            match &request.0 {
                ClientMessage::ListAcpSessions { command, .. } => {
                    assert_ne!(command, "old-installed")
                }
                ClientMessage::CancelAcpSessionCatalog { request_id: 99 } => canceled = true,
                _ => {}
            }
        }
        assert_eq!(canceled, started);
        let received = fixture.app.world().resource::<Messages<CatalogReceived>>();
        let mut reader = received.get_cursor();
        assert!(
            reader
                .read(received)
                .all(|received| received.operation != fixture.read)
        );
    }
}

#[test]
fn pending_readiness_keeps_source_until_wire_cancellation_and_reuses_its_identity() {
    let mut fixture = QueuedCatalogFixture::new(true);
    fixture.app.update();
    <crate::AgentSettings as SettingsSection>::get_mut_in(fixture.app.world_mut())
        .unwrap()
        .acp
        .clear();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.agent)
        .remove::<(Checked, InstalledAgent)>();
    fixture.app.update();
    assert!(fixture.app.world().get_entity(fixture.source).is_ok());
    let requests = fixture.app.world().resource::<Messages<ServiceRequest>>();
    let mut reader = requests.get_cursor();
    assert!(reader.read(requests).any(|request| matches!(
        request.0,
        ClientMessage::CancelAcpSessionCatalog { request_id: 99 }
    )));
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.agent)
        .insert((InstalledAgent, fixture.snapshot.clone()));
    fixture.app.update();
    assert!(fixture.app.world().get_entity(fixture.source).is_ok());
}

#[test]
fn configured_catalog_failure_blocks_fallback_until_the_source_is_removed() {
    let settings = crate::AgentSettings {
        acp: vec![crate::AcpAgentConfig {
            id: "codex".into(),
            name: "Codex".into(),
            command: "npx".into(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: None,
            version: None,
        }],
        ..Default::default()
    };
    let mut app = App::new();
    app.add_plugins((
        (
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            TimePlugin,
        ),
        ProviderPlugin,
        CatalogPlugin,
    ));
    app.world_mut().spawn(settings);
    app.world_mut().spawn((SessionManagerView, PageReady));
    app.update();
    let source = app
        .world_mut()
        .query_filtered::<Entity, With<CatalogSource>>()
        .single(app.world())
        .unwrap();
    assert_eq!(
        app.world().get::<CatalogCapability>(source),
        Some(&CatalogCapability::Unprobed)
    );
    let fallback = app
        .world_mut()
        .run_system_once(|entries: ProviderEntries| {
            entries.allows_fallback(&AgentFamily::from("codex"))
        })
        .unwrap();
    assert!(!fallback);
    app.world_mut().spawn(ServiceConnected);
    app.update();
    assert_eq!(
        app.world().get::<CatalogCapability>(source),
        Some(&CatalogCapability::Failed)
    );
    assert!(
        app.world()
            .get::<vmux_ecs::OperationError>(source)
            .is_some()
    );
    let fallback = app
        .world_mut()
        .run_system_once(|entries: ProviderEntries| {
            entries.allows_fallback(&AgentFamily::from("codex"))
        })
        .unwrap();
    assert!(!fallback);
    assert!(
        app.world_mut()
            .query::<&CatalogRead>()
            .iter(app.world())
            .next()
            .is_none()
    );
    <crate::AgentSettings as SettingsSection>::get_mut_in(app.world_mut())
        .unwrap()
        .acp
        .clear();
    app.update();
    assert!(app.world().get_entity(source).is_err());
    let fallback = app
        .world_mut()
        .run_system_once(|entries: ProviderEntries| {
            entries.allows_fallback(&AgentFamily::from("codex"))
        })
        .unwrap();
    assert!(fallback);
}

#[test]
fn catalog_results_preserve_mismatched_requests_and_materialize_source_entries() {
    let mut app = App::new();
    app.add_plugins((
        (
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            TimePlugin,
        ),
        ProviderPlugin,
        CatalogPlugin,
    ));
    app.world_mut().spawn((SessionManagerView, PageReady));
    app.world_mut().spawn(ServiceConnected);
    let source = app
        .world_mut()
        .spawn((
            CatalogSource,
            CatalogOrigin::Acp,
            CatalogCapability::Pending,
            CatalogGeneration(1),
            AgentId("codex".into()),
            Name::new("Codex"),
        ))
        .id();
    let operation = app
        .world_mut()
        .spawn((
            AcpCatalogRead,
            CatalogRead {
                generation: 1,
                wire_id: 7,
            },
            vmux_ecs::OperationBundle::try_new("provider catalog")
                .unwrap()
                .running(),
            ChildOf(source),
        ))
        .id();
    app.world_mut()
        .entity_mut(source)
        .insert(EntityTarget::<CatalogRead>::new(operation));
    app.world_mut()
        .entity_mut(operation)
        .insert(CatalogStarted(Instant::now()));
    let mut controls = app.world_mut().query::<&mut CatalogControl>();
    let mut control = controls.single_mut(app.world_mut()).unwrap();
    control.active = true;
    control.generation = 1;
    app.world_mut().write_message(AcpCatalogReceived {
        request_id: 7,
        agent_id: "other".into(),
        agent_name: "Other".into(),
        supported: true,
        sessions: Vec::new(),
        error: None,
    });
    app.update();
    assert_eq!(
        Entity::from(
            *app.world()
                .get::<EntityTarget<CatalogRead>>(source)
                .unwrap()
        ),
        operation
    );
    assert_eq!(
        app.world().get::<vmux_ecs::OperationState>(operation),
        Some(&vmux_ecs::OperationState::Running)
    );
    app.world_mut().write_message(AcpCatalogReceived {
        request_id: 7,
        agent_id: "codex".into(),
        agent_name: "Codex".into(),
        supported: true,
        sessions: vec![AcpProviderSession {
            id: "native-id".into(),
            title: "Canonical catalog".into(),
            cwd: "/work".into(),
            updated_at: "2026-11-13T08:00:00Z".into(),
        }],
        error: None,
    });
    app.update();
    let name = app
        .world_mut()
        .run_system_once(|entries: ProviderEntries| {
            entries
                .get("acp:codex", "native-id")
                .map(|entry| entry.name.as_str().to_string())
        })
        .unwrap();
    assert_eq!(name.as_deref(), Some("Canonical catalog"));
    assert_eq!(
        app.world().get::<CatalogCapability>(source),
        Some(&CatalogCapability::Supported)
    );
    assert_eq!(
        app.world().get::<vmux_ecs::OperationState>(operation),
        Some(&vmux_ecs::OperationState::Succeeded)
    );
}

#[test]
fn acp_catalog_normalizes_provider_sessions() {
    let received = AcpCatalogReceived {
        request_id: 1,
        agent_id: "example-acp".into(),
        agent_name: "Example".into(),
        supported: true,
        sessions: vec![AcpProviderSession {
            id: "provider-session".into(),
            cwd: "/work/example".into(),
            title: "Review changes".into(),
            updated_at: "1970-01-01T00:00:01Z".into(),
        }],
        error: None,
    };

    assert_eq!(
        Vec::<ProviderSession>::from(&received),
        vec![ProviderSession {
            kind: "acp:example-acp".into(),
            sid: "provider-session".into(),
            agent: "example-acp".into(),
            agent_name: "Example".into(),
            name: "Review changes".into(),
            cwd: "/work/example".into(),
            created_at: 1_000,
            updated_at: 1_000,
            conversation_title: "Review changes".into(),
            ..Default::default()
        }]
    );
}

#[test]
fn missing_provider_directory_upgrades_from_parent_watch() {
    let home = tempfile::tempdir().unwrap();
    let paths = SourcePaths {
        codex: home.path().join(".codex"),
        claude: home.path().join(".claude"),
        vibe: home.path().join(".vibe"),
    };
    let (_, receiver) = ChannelSender::unbounded();
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        FileWatchPlugin,
    ))
    .add_systems(
        Update,
        reconcile_targets
            .after(FileWatchSet::Receive)
            .before(FileWatchSet::Reconcile),
    );
    let runtime = app
        .world_mut()
        .spawn((
            paths.clone(),
            Runtime {
                conversation_rx: receiver,
                pending_changes: SourceChanges::default(),
                watched: HashMap::new(),
                watches_dirty: true,
                sources: SourceKind::ALL.into_iter().collect(),
                watch_codex_activity: false,
                manager: true,
                conversation_watch: None,
            },
        ))
        .id();

    app.update();
    assert_eq!(
        app.world()
            .get::<Runtime>(runtime)
            .unwrap()
            .watched
            .get(home.path()),
        Some(&false)
    );
    assert!(
        app.world_mut()
            .query_filtered::<&FileWatch, (With<SourceWatch>, With<Watching>)>()
            .iter(app.world())
            .any(|watch| watch.path == home.path() && watch.mode == WatchMode::NonRecursive)
    );

    fs::create_dir_all(&paths.codex).unwrap();
    app.world_mut()
        .get_mut::<Runtime>(runtime)
        .unwrap()
        .watches_dirty = true;
    app.update();
    assert_eq!(
        app.world()
            .get::<Runtime>(runtime)
            .unwrap()
            .watched
            .get(&paths.codex),
        Some(&false)
    );
    assert!(
        app.world_mut()
            .query_filtered::<&FileWatch, (With<SourceWatch>, With<Watching>)>()
            .iter(app.world())
            .any(|watch| { watch.path == paths.codex && watch.mode == WatchMode::NonRecursive })
    );
}

#[test]
fn recreated_provider_directory_replaces_the_stale_watch() {
    let home = tempfile::tempdir().unwrap();
    let paths = SourcePaths {
        codex: home.path().join(".codex"),
        claude: home.path().join(".claude"),
        vibe: home.path().join(".vibe"),
    };
    let sessions = paths.codex.join("sessions");
    fs::create_dir_all(&sessions).unwrap();
    let (_, receiver) = ChannelSender::unbounded();
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        FileWatchPlugin,
    ))
    .add_systems(
        Update,
        reconcile_targets
            .after(FileWatchSet::Receive)
            .before(FileWatchSet::Reconcile),
    );
    let runtime = app
        .world_mut()
        .spawn((
            paths,
            Runtime {
                conversation_rx: receiver,
                pending_changes: SourceChanges::default(),
                watched: HashMap::new(),
                watches_dirty: true,
                sources: SourceKind::ALL.into_iter().collect(),
                watch_codex_activity: false,
                manager: true,
                conversation_watch: None,
            },
        ))
        .id();

    app.update();
    assert_eq!(
        app.world()
            .get::<Runtime>(runtime)
            .unwrap()
            .watched
            .get(&sessions),
        Some(&true)
    );
    fs::remove_dir(&sessions).unwrap();
    app.world_mut()
        .get_mut::<Runtime>(runtime)
        .unwrap()
        .watches_dirty = true;
    app.update();
    assert!(
        !app.world()
            .get::<Runtime>(runtime)
            .unwrap()
            .watched
            .contains_key(&sessions)
    );
    fs::create_dir(&sessions).unwrap();
    app.world_mut()
        .get_mut::<Runtime>(runtime)
        .unwrap()
        .watches_dirty = true;
    app.update();

    assert_eq!(
        app.world()
            .get::<Runtime>(runtime)
            .unwrap()
            .watched
            .get(&sessions),
        Some(&true)
    );
    assert!(
        app.world_mut()
            .query_filtered::<&FileWatch, (With<SourceWatch>, With<Watching>)>()
            .iter(app.world())
            .any(|watch| watch.path == sessions && watch.mode == WatchMode::Recursive)
    );
}

#[test]
fn codex_watch_classifies_only_catalog_inputs() {
    let home = tempfile::tempdir().unwrap();
    let paths = SourcePaths {
        codex: home.path().join(".codex"),
        claude: home.path().join(".claude"),
        vibe: home.path().join(".vibe"),
    };
    let modified = FileWatchEventKind::Modified;
    let rollout = paths
        .codex
        .join("sessions/2026/11/01/rollout-session-id.jsonl");

    assert_eq!(
        SourceChange::try_from((
            &paths,
            modified,
            paths.codex.join("logs_2.sqlite-wal").as_path()
        ))
        .ok(),
        None
    );
    assert_eq!(
        SourceChange::try_from((
            &paths,
            modified,
            paths.codex.join("state_5.sqlite-wal").as_path()
        ))
        .ok(),
        Some(SourceChange::CodexArchives)
    );
    assert_eq!(
        SourceChange::try_from((
            &paths,
            modified,
            paths.codex.join("session_index.jsonl").as_path()
        ))
        .ok(),
        Some(SourceChange::Scan(SourceKind::Codex))
    );
    assert_eq!(
        SourceChange::try_from((&paths, modified, rollout.as_path())).ok(),
        Some(SourceChange::CodexActivity(rollout))
    );
}

#[test]
fn bounded_lines_skip_an_oversized_record_without_losing_the_next_one() {
    let mut input = vec![b'x'; PROVIDER_LINE_LIMIT + 1];
    input.extend_from_slice(b"\nvalid\n");

    let lines = BoundedLines::from(Cursor::new(input)).collect::<Vec<_>>();

    assert_eq!(lines, vec!["valid"]);
}

#[test]
fn native_scan_intents_are_canceled_when_their_runtime_is_absent() {
    let mut fixture = CatalogFixture::new();
    let source = fixture
        .app
        .world_mut()
        .spawn((SourceBundle::from(SourceKind::Codex), ScanRequested))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(source)
        .insert(CatalogCapability::Pending);
    fixture.app.update();
    assert!(fixture.app.world().get::<ScanRequested>(source).is_none());
    assert_eq!(
        fixture.app.world().get::<CatalogCapability>(source),
        Some(&CatalogCapability::Unprobed)
    );
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&ScanTask>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}

#[test]
fn a_native_provider_click_survives_pending_acp_discovery() {
    let cwd = tempfile::tempdir().unwrap();
    let mut fixture = ImportFixture::new(cwd.path().to_path_buf());
    let source = fixture
        .app
        .world_mut()
        .spawn((
            CatalogSource,
            CatalogOrigin::Acp,
            CatalogCapability::Pending,
            CatalogGeneration(1),
            AgentId("codex-acp".into()),
        ))
        .id();
    let view = fixture.origin();
    fixture.app.world_mut().entity_mut(view).insert((
        SessionView,
        PageReady,
        vmux_ecs::KeyboardOwner,
        PageMetadata {
            url: String::from(SessionRouteUrl(
                &Route::Provider {
                    kind: "acp:codex".into(),
                    sid: "provider-session".into(),
                },
                "vmux",
            )),
            ..Default::default()
        },
    ));
    fixture.app.update();
    assert!(fixture.created.lock().unwrap().is_empty());
    let operation = fixture
        .app
        .world_mut()
        .spawn((
            CatalogRead {
                generation: 2,
                wire_id: 0,
            },
            ChildOf(source),
            vmux_ecs::OperationBundle::try_new("provider catalog")
                .unwrap()
                .running(),
        ))
        .id();
    fixture.app.world_mut().entity_mut(source).insert((
        CatalogGeneration(2),
        EntityTarget::<CatalogRead>::new(operation),
    ));
    fixture.app.world_mut().write_message(CatalogReceived {
        operation,
        supported: true,
        result: Ok(vec![ProviderSession {
            kind: "acp:codex-acp".into(),
            sid: "provider-session".into(),
            agent: "codex-acp".into(),
            name: "ACP session".into(),
            cwd: cwd.path().to_string_lossy().into_owned(),
            ..Default::default()
        }]),
    });
    fixture.app.update();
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
}

#[test]
fn a_waiting_provider_page_resumes_when_its_catalog_result_arrives() {
    let cwd = tempfile::tempdir().unwrap();
    let mut fixture = ImportFixture::new(cwd.path().to_path_buf());
    let source = fixture
        .app
        .world()
        .get::<ChildOf>(fixture.entry)
        .unwrap()
        .parent();
    fixture.app.world_mut().despawn(fixture.entry);
    let operation = fixture
        .app
        .world_mut()
        .spawn((
            CatalogRead {
                generation: 2,
                wire_id: 0,
            },
            ChildOf(source),
            vmux_ecs::OperationBundle::try_new("provider catalog")
                .unwrap()
                .running(),
        ))
        .id();
    fixture.app.world_mut().entity_mut(source).insert((
        CatalogGeneration(2),
        EntityTarget::<CatalogRead>::new(operation),
        CatalogCapability::Pending,
    ));
    let view = fixture.origin();
    fixture.app.world_mut().entity_mut(view).insert((
        SessionView,
        PageReady,
        vmux_ecs::KeyboardOwner,
        PageMetadata {
            url: String::from(SessionRouteUrl(
                &Route::Provider {
                    kind: "acp:codex".into(),
                    sid: "provider-session".into(),
                },
                "vmux",
            )),
            ..Default::default()
        },
    ));
    fixture.app.update();
    assert!(matches!(
        fixture.app.world().get::<ProviderResumeStatus>(view),
        Some(ProviderResumeStatus { failed: false })
    ));
    assert!(fixture.pages().is_empty());
    fixture.app.world_mut().write_message(CatalogReceived {
        operation,
        supported: true,
        result: Ok(vec![ProviderSession {
            kind: "acp:codex".into(),
            sid: "provider-session".into(),
            agent: "codex".into(),
            name: "Provider task".into(),
            cwd: cwd.path().to_string_lossy().into_owned(),
            ..Default::default()
        }]),
    });
    fixture.app.update();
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
}

#[test]
fn provider_waiting_page_retains_catalog_work_without_a_manager() {
    let mut app = App::new();
    app.add_plugins((
        (
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            TimePlugin,
        ),
        ProviderPlugin,
        CatalogPlugin,
    ));
    app.world_mut().spawn(ServiceConnected);
    let source = app
        .world_mut()
        .spawn((
            CatalogSource,
            CatalogOrigin::Acp,
            CatalogCapability::Pending,
            CatalogGeneration(1),
            AgentId("codex".into()),
        ))
        .id();
    let operation = app
        .world_mut()
        .spawn((
            AcpCatalogRead,
            CatalogRead {
                generation: 1,
                wire_id: 7,
            },
            CatalogStarted(Instant::now()),
            vmux_ecs::OperationBundle::try_new("provider catalog")
                .unwrap()
                .running(),
            ChildOf(source),
        ))
        .id();
    app.world_mut()
        .entity_mut(source)
        .insert(EntityTarget::<CatalogRead>::new(operation));
    let page = app
        .world_mut()
        .spawn((
            SessionView,
            PageReady,
            vmux_ecs::KeyboardOwner,
            PageMetadata {
                url: String::from(SessionRouteUrl(
                    &Route::Provider {
                        kind: "acp:codex".into(),
                        sid: "pending".into(),
                    },
                    "vmux",
                )),
                ..Default::default()
            },
        ))
        .id();
    app.update();
    assert_eq!(
        app.world().get::<vmux_ecs::OperationState>(operation),
        Some(&vmux_ecs::OperationState::Running)
    );
    assert_eq!(
        Entity::from(
            *app.world()
                .get::<EntityTarget<CatalogRead>>(source)
                .unwrap()
        ),
        operation
    );
    app.world_mut().despawn(page);
    app.update();
    assert_eq!(
        app.world().get::<vmux_ecs::OperationState>(operation),
        Some(&vmux_ecs::OperationState::Canceled)
    );
    assert!(
        app.world()
            .get::<EntityTarget<CatalogRead>>(source)
            .is_none()
    );
}
