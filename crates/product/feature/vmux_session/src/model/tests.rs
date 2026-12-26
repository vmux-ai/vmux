use std::path::PathBuf;
use vmux_ecs::time::TimePlugin;

use super::*;
use bevy_ecs::reflect::AppTypeRegistry;
use bevy_ecs::system::RunSystemOnce;
use vmux_ecs::{CreatedAt, Cwd, Description, Order, PageMetadata};

#[derive(Resource, Default)]
struct Cleaned(Vec<Entity>);

impl Cleaned {
    fn record(trigger: On<Cleanup>, mut cleaned: ResMut<Cleaned>) {
        cleaned.0.push(trigger.event_target());
    }
}

#[test]
fn agent_clients_share_their_provider_family() {
    for id in ["codex", "codex-cli", "Codex ACP"] {
        assert_eq!(AgentFamily::of(id), AgentFamily::of("codex"));
        assert_eq!(AgentFamily::of(id).name(id), "Codex");
    }
    for id in ["claude", "claude-code", "Claude Desktop"] {
        assert_eq!(AgentFamily::of(id), AgentFamily::of("claude"));
        assert_eq!(AgentFamily::of(id).name(id), "Claude");
    }
    for id in ["vibe", "mistral-vibe", "Vibe Desktop"] {
        assert_eq!(AgentFamily::of(id), AgentFamily::of("vibe"));
        assert_eq!(AgentFamily::of(id).name(id), "Mistral Vibe");
    }
}

#[test]
fn creation_uses_configured_default_stage_and_common_components() {
    let mut app = App::new();
    app.add_plugins((
        crate::mutation::MutationPlugin,
        EntityPlugin,
        MetadataPlugin,
        StagePlugin,
    ));
    let request = CreateRequest::new(
        "Task",
        "Description",
        PathBuf::from("/tmp/project"),
        Some(AgentId("codex".into())),
    );
    let expected_id = request.id.clone();
    app.world_mut()
        .resource_mut::<Messages<CreateRequest>>()
        .write(request);

    app.update();

    let mut sessions = app
        .world_mut()
        .query_filtered::<(&SessionId, &Name, &Description, &Cwd, &Stage, &AgentId), With<Session>>(
        );
    let (id, name, description, cwd, stage, agent) = sessions.single(app.world()).unwrap();
    assert_eq!(id, &expected_id);
    assert_eq!(name.as_str(), "Task");
    assert_eq!(description.0, "Description");
    assert_eq!(cwd.0, PathBuf::from("/tmp/project"));
    assert_eq!(stage.0.0, "in_progress");
    assert_eq!(agent.0, "codex");
}

#[test]
fn provider_import_preserves_time_without_marking_a_local_task() {
    let mut app = App::new();
    app.add_plugins((crate::mutation::MutationPlugin, EntityPlugin, StagePlugin));
    let request = CreateRequest::imported(
        "Imported",
        "Provider session",
        PathBuf::from("/tmp/project"),
        AgentId("codex".into()),
        100,
        200,
    );
    app.world_mut()
        .resource_mut::<Messages<CreateRequest>>()
        .write(request);

    app.update();

    let mut sessions = app
        .world_mut()
        .query_filtered::<(&CreatedAt, &LastActivatedAt, Has<LocalTask>), With<Session>>();
    let (created, activated, local) = sessions.single(app.world()).unwrap();
    assert_eq!(created.0, 100);
    assert_eq!(activated.0, 200);
    assert!(!local);
}

#[test]
fn stage_definitions_are_available_after_update() {
    let mut app = App::new();
    app.add_plugins((crate::mutation::MutationPlugin, StagePlugin));

    app.update();
    app.update();

    let mut definitions = app
        .world_mut()
        .query_filtered::<(&StageId, &Order), With<StageDefinition>>()
        .iter(app.world())
        .map(|(id, order)| (id.0.clone(), order.0))
        .collect::<Vec<_>>();
    definitions.sort_by_key(|(_, order)| *order);
    assert_eq!(
        definitions,
        vec![
            ("in_progress".into(), 10),
            ("in_review".into(), 20),
            ("done".into(), 30),
            ("canceled".into(), 40),
        ]
    );
}

#[test]
fn archive_is_independent_from_stage() {
    let mut app = App::new();
    app.add_plugins((crate::mutation::MutationPlugin, EntityPlugin, StagePlugin));
    let session = app
        .world_mut()
        .spawn((Session, SessionId("session-1".into())))
        .id();

    app.world_mut()
        .resource_mut::<Messages<ArchiveRequest>>()
        .write(ArchiveRequest {
            id: SessionId("session-1".into()),
            archived_at: Some(10),
        });
    app.update();
    assert_eq!(app.world().get::<ArchivedAt>(session).unwrap().0, 10);

    app.world_mut()
        .resource_mut::<Messages<ArchiveRequest>>()
        .write(ArchiveRequest {
            id: SessionId("session-1".into()),
            archived_at: None,
        });
    app.update();
    assert!(app.world().get::<ArchivedAt>(session).is_none());
}

#[test]
fn stage_change_rejects_unknown_stage_and_records_transition_time() {
    let mut app = App::new();
    app.add_plugins((crate::mutation::MutationPlugin, StagePlugin));
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("session-1".into()),
            Stage(StageId("in_progress".into())),
            StageChangedAt(1),
        ))
        .id();
    app.update();

    app.world_mut()
        .resource_mut::<Messages<StageChangeRequest>>()
        .write(StageChangeRequest {
            id: SessionId("session-1".into()),
            stage: StageId("missing".into()),
        });
    app.update();
    assert_eq!(
        app.world().get::<Stage>(session).unwrap().0.0,
        "in_progress"
    );
    assert_eq!(app.world().get::<StageChangedAt>(session).unwrap().0, 1);

    app.world_mut()
        .resource_mut::<Messages<StageChangeRequest>>()
        .write(StageChangeRequest {
            id: SessionId("session-1".into()),
            stage: StageId("done".into()),
        });
    app.update();
    assert_eq!(app.world().get::<Stage>(session).unwrap().0.0, "done");
    assert!(app.world().get::<StageChangedAt>(session).unwrap().0 > 1);
}

#[test]
fn provider_stage_change_creates_and_updates_one_durable_override() {
    let mut app = App::new();
    app.add_plugins((crate::mutation::MutationPlugin, EntityPlugin, StagePlugin));
    app.update();

    app.world_mut()
        .resource_mut::<Messages<ProviderStageChangeRequest>>()
        .write(ProviderStageChangeRequest {
            kind: ProviderKind("codex".into()),
            id: ProviderSessionId("provider-session".into()),
            stage: StageId("done".into()),
            source_updated_at: 10,
        });
    app.update();

    let mut overrides = app.world_mut().query_filtered::<(
        Entity,
        &ProviderKind,
        &ProviderSessionId,
        &Stage,
        &StageChangedAt,
    ), With<ProviderStage>>();
    let (entity, kind, id, stage, changed_at) = overrides.single(app.world()).unwrap();
    assert_eq!(kind.0, "codex");
    assert_eq!(id.0, "provider-session");
    assert_eq!(stage.0.0, "done");
    assert!(changed_at.0 > 0);

    app.world_mut()
        .resource_mut::<Messages<ProviderStageChangeRequest>>()
        .write(ProviderStageChangeRequest {
            kind: ProviderKind("codex".into()),
            id: ProviderSessionId("provider-session".into()),
            stage: StageId("in_review".into()),
            source_updated_at: 20,
        });
    app.update();

    let mut overrides = app
        .world_mut()
        .query_filtered::<(Entity, &Stage), With<ProviderStage>>();
    let (updated, stage) = overrides.single(app.world()).unwrap();
    assert_eq!(updated, entity);
    assert_eq!(stage.0.0, "in_review");

    app.world_mut().get_mut::<StageChangedAt>(entity).unwrap().0 = 1;
    app.world_mut()
        .resource_mut::<Messages<ProviderStageChangeRequest>>()
        .write(ProviderStageChangeRequest {
            kind: ProviderKind("codex".into()),
            id: ProviderSessionId("provider-session".into()),
            stage: StageId("in_review".into()),
            source_updated_at: 30,
        });
    app.update();

    assert!(app.world().get::<StageChangedAt>(entity).unwrap().0 > 1);
}

#[test]
fn provider_stage_requests_in_one_frame_keep_one_identity_and_the_latest_selection() {
    let mut app = App::new();
    app.add_plugins((crate::mutation::MutationPlugin, EntityPlugin, StagePlugin));
    app.update();
    for (stage, updated_at) in [("done", 10), ("in_progress", 20)] {
        app.world_mut().write_message(ProviderStageChangeRequest {
            kind: ProviderKind("codex".into()),
            id: ProviderSessionId("provider-session".into()),
            stage: StageId(stage.into()),
            source_updated_at: updated_at,
        });
    }
    app.update();
    let (stage, updated_at) = app
        .world_mut()
        .query_filtered::<(&Stage, &SourceUpdatedAt), With<ProviderStage>>()
        .single(app.world())
        .unwrap();
    assert_eq!(stage.0.0, "in_progress");
    assert_eq!(updated_at.0, 20);
}

#[test]
fn provider_archive_change_creates_and_updates_one_durable_override() {
    let mut app = App::new();
    app.add_plugins((crate::mutation::MutationPlugin, EntityPlugin, StagePlugin));
    let request = ProviderArchiveRequest {
        kind: ProviderKind("acp:codex".into()),
        id: ProviderSessionId("provider-session".into()),
        archived: true,
        source_updated_at: 10,
        native: false,
    };

    app.world_mut()
        .resource_mut::<Messages<ProviderArchiveRequest>>()
        .write(request.clone());
    app.update();

    let mut overrides = app
        .world_mut()
        .query_filtered::<(Entity, &SourceUpdatedAt, Option<&ArchivedAt>), With<ProviderArchive>>();
    let (entity, source_updated_at, archived_at) = overrides.single(app.world()).unwrap();
    assert_eq!(source_updated_at.0, 10);
    assert!(archived_at.is_some());

    app.world_mut()
        .resource_mut::<Messages<ProviderArchiveRequest>>()
        .write(ProviderArchiveRequest {
            archived: false,
            source_updated_at: 20,
            ..request
        });
    app.update();

    let mut overrides = app
        .world_mut()
        .query_filtered::<(Entity, &SourceUpdatedAt, Has<ArchivedAt>), With<ProviderArchive>>();
    let (updated, source_updated_at, archived) = overrides.single(app.world()).unwrap();
    assert_eq!(updated, entity);
    assert_eq!(source_updated_at.0, 20);
    assert!(!archived);
}

#[test]
fn native_provider_archive_persists_before_the_provider_write_finishes() {
    let mut app = App::new();
    app.add_plugins((crate::mutation::MutationPlugin, EntityPlugin, StagePlugin));
    app.world_mut()
        .resource_mut::<Messages<ProviderArchiveRequest>>()
        .write(ProviderArchiveRequest {
            kind: ProviderKind("acp:codex".into()),
            id: ProviderSessionId("provider-session".into()),
            archived: true,
            source_updated_at: 40,
            native: true,
        });

    app.update();

    let mut overrides = app
        .world_mut()
        .query_filtered::<(&SourceUpdatedAt, &ArchivedAt), With<ProviderArchive>>();
    let (source_updated_at, archived_at) = overrides.single(app.world()).unwrap();
    assert_eq!(source_updated_at.0, 40);
    assert_eq!(archived_at.0, 40);
    let writes = app
        .world_mut()
        .resource_mut::<Messages<ProviderArchiveWriteRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(writes.len(), 1);
    assert!(writes[0].archived);
}

#[test]
fn native_archive_coalesces_latest_intent_and_ignores_duplicate_completions() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, crate::DomainPlugin));
    let kind = ProviderKind("acp:codex".into());
    let id = ProviderSessionId("provider-session".into());
    app.world_mut().write_message(ProviderArchiveRequest {
        kind: kind.clone(),
        id: id.clone(),
        archived: true,
        source_updated_at: 40,
        native: true,
    });
    app.update();
    let first = app
        .world_mut()
        .resource_mut::<Messages<ProviderArchiveWriteRequest>>()
        .drain()
        .next()
        .unwrap();
    app.world_mut().write_message(ProviderArchiveRequest {
        kind: kind.clone(),
        id: id.clone(),
        archived: false,
        source_updated_at: 80,
        native: true,
    });
    app.update();
    assert!(
        app.world_mut()
            .resource_mut::<Messages<ProviderArchiveWriteRequest>>()
            .drain()
            .next()
            .is_none()
    );
    let completed = ProviderArchiveCompleted {
        kind: kind.clone(),
        id: id.clone(),
        archived: true,
        revision: first.revision,
        success: true,
    };
    app.world_mut().write_message(completed.clone());
    app.update();
    let writes = app
        .world_mut()
        .resource_mut::<Messages<ProviderArchiveWriteRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(writes.len(), 1);
    assert!(!writes[0].archived);
    assert_ne!(writes[0].revision, first.revision);
    app.world_mut().write_message(completed);
    app.world_mut().write_message(ProviderArchiveCompleted {
        kind,
        id,
        archived: false,
        revision: writes[0].revision,
        success: true,
    });
    app.update();
    assert!(
        app.world_mut()
            .resource_mut::<Messages<ProviderArchiveWriteRequest>>()
            .drain()
            .next()
            .is_none()
    );
    let mut overrides = app
        .world_mut()
        .query_filtered::<(&SourceUpdatedAt, Has<ArchivedAt>), With<ProviderArchive>>();
    let (updated, archived) = overrides.single(app.world()).unwrap();
    assert_eq!(updated.0, 80);
    assert!(!archived);
}

#[test]
fn removing_an_archive_owner_discards_its_late_write_completion() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, crate::DomainPlugin));
    let kind = ProviderKind("acp:codex".into());
    let id = ProviderSessionId("provider-session".into());
    app.world_mut().write_message(ProviderArchiveRequest {
        kind: kind.clone(),
        id: id.clone(),
        archived: true,
        source_updated_at: 40,
        native: true,
    });
    app.update();
    let first = app
        .world_mut()
        .resource_mut::<Messages<ProviderArchiveWriteRequest>>()
        .drain()
        .next()
        .unwrap();
    app.world_mut().write_message(ProviderArchiveRequest {
        kind: kind.clone(),
        id: id.clone(),
        archived: false,
        source_updated_at: 80,
        native: true,
    });
    app.update();
    let mut owners = app
        .world_mut()
        .query_filtered::<Entity, With<ProviderArchive>>();
    let owner = owners.single(app.world()).unwrap();
    app.world_mut().entity_mut(owner).despawn();
    app.world_mut().write_message(ProviderArchiveCompleted {
        kind,
        id,
        archived: true,
        revision: first.revision,
        success: true,
    });
    app.update();
    assert!(
        app.world_mut()
            .resource_mut::<Messages<ProviderArchiveWriteRequest>>()
            .drain()
            .next()
            .is_none()
    );
    assert_eq!(owners.iter(app.world()).count(), 0);
}

#[test]
fn duplicate_creation_requests_create_one_session() {
    let mut app = App::new();
    app.add_plugins((crate::mutation::MutationPlugin, EntityPlugin, StagePlugin));
    let request = CreateRequest::new("Task", "", PathBuf::new(), None);
    app.world_mut()
        .resource_mut::<Messages<CreateRequest>>()
        .write_batch([request.clone(), request]);

    app.update();

    let count = app
        .world_mut()
        .query_filtered::<Entity, With<Session>>()
        .iter(app.world())
        .count();
    assert_eq!(count, 1);
}

#[test]
fn cleanup_request_targets_the_canonical_session() {
    let mut app = App::new();
    app.add_plugins((crate::mutation::MutationPlugin, EntityPlugin, StagePlugin))
        .init_resource::<Cleaned>()
        .add_observer(Cleaned::record);
    let session = app
        .world_mut()
        .spawn((Session, SessionId("session-1".into())))
        .id();
    app.world_mut()
        .resource_mut::<Messages<CleanupRequest>>()
        .write(CleanupRequest {
            sessions: vec![SessionId("session-1".into())],
            providers: Vec::new(),
        });

    app.update();

    assert_eq!(app.world().resource::<Cleaned>().0, vec![session]);
    assert!(app.world().get_entity(session).is_err());
}

#[test]
fn cleanup_removes_linked_provider_copies_and_can_restore_visibility() {
    let mut app = App::new();
    app.add_plugins((crate::mutation::MutationPlugin, EntityPlugin, StagePlugin));
    for id in ["canonical", "duplicate"] {
        app.world_mut().spawn((
            Session,
            SessionId(id.into()),
            ProviderKind("acp:codex".into()),
            ProviderSessionId("provider-session".into()),
        ));
    }
    let key = ProviderSessionKey::new(
        ProviderKind("acp:codex".into()),
        ProviderSessionId("provider-session".into()),
    );
    app.world_mut()
        .resource_mut::<Messages<CleanupRequest>>()
        .write(CleanupRequest {
            sessions: vec![SessionId("canonical".into())],
            providers: Vec::new(),
        });

    app.update();

    let count = app
        .world_mut()
        .query_filtered::<Entity, With<Session>>()
        .iter(app.world())
        .count();
    assert_eq!(count, 0);
    let has_tombstone = |app: &mut App, key: &ProviderSessionKey| {
        let kind = key.kind.0.clone();
        let id = key.id.0.clone();
        app.world_mut()
            .run_system_once(move |tombstones: ProviderSessionTombstones| {
                tombstones.contains(&kind, &id)
            })
            .unwrap()
    };
    assert!(has_tombstone(&mut app, &key));

    app.world_mut()
        .resource_mut::<Messages<ProviderSessionRestoreRequest>>()
        .write(ProviderSessionRestoreRequest {
            keys: vec![key.clone()],
        });
    app.update();

    assert!(!has_tombstone(&mut app, &key));
    let tombstones = app
        .world_mut()
        .query_filtered::<Entity, With<ProviderSessionTombstone>>()
        .iter(app.world())
        .count();
    assert_eq!(tombstones, 0);
}

#[test]
fn reserved_id_creation_is_idempotent_with_matching_operation_id() {
    let mut app = App::new();
    app.add_plugins(crate::SessionDomainPlugin);
    let reserved = SessionId::new("reserved-id-1");
    let request = CreateRequest::with_id(
        reserved.clone(),
        "Reserved",
        "desc",
        PathBuf::from("/tmp"),
        Some(AgentId("codex".into())),
    )
    .with_operation_id("op-reserved-1");
    app.world_mut().write_message(request.clone());
    app.update();
    app.world_mut().write_message(request);
    app.update();

    let ids: Vec<_> = app
        .world_mut()
        .query_filtered::<&SessionId, With<Session>>()
        .iter(app.world())
        .cloned()
        .collect();
    assert_eq!(ids, vec![reserved]);
}

#[test]
fn domain_plugin_registers_its_durable_components() {
    let mut app = App::new();
    app.add_plugins((TimePlugin, vmux_ecs::OperationPlugin, crate::DomainPlugin));
    let registry = app.world().resource::<AppTypeRegistry>().read();
    let filter = vmux_contract::store::WorkspaceStored::filter(&registry);

    assert!(filter.is_allowed::<Session>());
    assert!(filter.is_allowed::<SetupPending>());
    assert!(filter.is_allowed::<SessionId>());
    assert!(filter.is_allowed::<AgentId>());
    assert!(filter.is_allowed::<ProviderStage>());
    assert!(filter.is_allowed::<ProviderArchive>());
    assert!(filter.is_allowed::<ProviderSessionTombstone>());
    assert!(filter.is_allowed::<SourceUpdatedAt>());
    assert!(filter.is_allowed::<ProviderKind>());
    assert!(filter.is_allowed::<ProviderSessionId>());
    assert!(filter.is_allowed::<AgentConversationTitle>());
    assert!(filter.is_allowed::<TitlePending>());
    assert!(filter.is_allowed::<InitialPromptSubmitted>());
    assert!(filter.is_allowed::<LocalTask>());
    assert!(filter.is_allowed::<Stage>());
    assert!(filter.is_allowed::<StageChangedAt>());
}

#[test]
fn activating_a_session_view_updates_the_session_timestamp() {
    let mut app = App::new();
    app.add_plugins((crate::mutation::MutationPlugin, EntityPlugin));
    let session = app.world_mut().spawn((Session, LastActivatedAt(1))).id();
    let stack = app
        .world_mut()
        .spawn(EntityTarget::<Session>::new(session))
        .id();

    app.world_mut().trigger(ActivateRequest { entity: stack });

    assert!(app.world().get::<LastActivatedAt>(session).unwrap().0 > 1);
}

#[cfg(feature = "app")]
#[test]
fn renamed_session_updates_view_metadata() {
    let mut app = App::new();
    app.add_plugins((crate::SessionDomainPlugin, MetadataClientPlugin));
    let session = app
        .world_mut()
        .spawn((Session, SessionId("session-1".into()), Name::new("Before")))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            EntityTarget::<Session>::new(session),
            PageMetadata {
                url: String::new(),
                title: String::new(),
                icon: Default::default(),
                bg_color: None,
            },
        ))
        .id();
    app.update();

    app.world_mut()
        .resource_mut::<Messages<RenameRequest>>()
        .write(RenameRequest {
            id: SessionId("session-1".into()),
            name: "After".into(),
        });
    app.update();

    let metadata = app.world().get::<PageMetadata>(stack).unwrap();
    assert_eq!(metadata.title, "After");
    assert_eq!(metadata.url, "vmux://sessions/session-1");
    assert_eq!(
        app.world().get::<AgentConversationTitle>(session),
        Some(&AgentConversationTitle("After".into()))
    );
}
#[test]
fn domain_rename_preserves_unrelated_page_projection() {
    let mut app = App::new();
    app.add_plugins(crate::SessionDomainPlugin);
    app.world_mut()
        .spawn((Session, SessionId("headless".into()), Name::new("Before")));
    let session = app
        .world_mut()
        .query_filtered::<Entity, With<Session>>()
        .single(app.world())
        .unwrap();
    let page = app
        .world_mut()
        .spawn((
            EntityTarget::<Session>::new(session),
            PageMetadata {
                title: "Owned by client".into(),
                url: "vmux://client/".into(),
                icon: Default::default(),
                bg_color: None,
            },
        ))
        .id();
    app.world_mut().write_message(RenameRequest {
        id: SessionId("headless".into()),
        name: "After".into(),
    });
    app.update();
    assert_eq!(app.world().get::<Name>(session).unwrap().as_str(), "After");
    let metadata = app.world().get::<PageMetadata>(page).unwrap();
    assert_eq!(metadata.title, "Owned by client");
    assert_eq!(metadata.url, "vmux://client/");
}

#[cfg(feature = "app")]
#[test]
fn binding_and_renaming_a_setup_session_preserves_its_topic_and_guide_title() {
    let mut app = App::new();
    app.add_plugins((
        crate::mutation::MutationPlugin,
        EntityPlugin,
        MetadataPlugin,
        MetadataClientPlugin,
        StagePlugin,
    ));
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId("setup-session".into()),
            Name::new("New conversation"),
            SetupPending,
        ))
        .id();
    let stack = app
        .world_mut()
        .spawn((
            EntityTarget::<Session>::new(session),
            PageMetadata {
                url: crate::Route::Setup.url(),
                title: "Setup Agent".into(),
                ..Default::default()
            },
        ))
        .id();
    let view = app
        .world_mut()
        .spawn((
            ChildOf(stack),
            PageMetadata {
                url: crate::Route::Setup.url(),
                title: "Setup Agent".into(),
                ..Default::default()
            },
        ))
        .id();
    app.update();
    app.world_mut().write_message(RenameRequest {
        id: SessionId("setup-session".into()),
        name: "Connected agent".into(),
    });
    app.update();
    for entity in [stack, view] {
        let page = app.world().get::<PageMetadata>(entity).unwrap();
        assert_eq!(page.url, "vmux://start/onboarding/agent");
        assert_eq!(page.title, "Setup Agent");
    }
    assert_eq!(
        app.world().get::<Name>(session).unwrap().as_str(),
        "Connected agent"
    );
}
