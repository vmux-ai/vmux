use super::*;
use crate::{CreateRequest, DomainPlugin, RenameRequest, SnapshotReceived};
use bevy_app::App;
#[cfg(feature = "app")]
use bevy_asset::AssetPlugin;
#[cfg(feature = "app")]
use bevy_ecs::system::Command;
use bevy_ecs::system::RunSystemOnce;
#[cfg(feature = "app")]
use bevy_time::TimePlugin;
#[cfg(feature = "app")]
use std::path::PathBuf;
use vmux_api::session::{AssistantBlock, Message};
#[cfg(feature = "app")]
use vmux_store::{LoadWorldSnapshot, UnloadEntity};

fn snapshot(app: &mut App) -> CatalogSnapshot {
    app.world_mut()
        .run_system_once(|sources: CatalogSources| sources.snapshot())
        .unwrap()
}

struct ProviderFixture {
    source: Entity,
    payload: ProviderSession,
}

impl ProviderFixture {
    fn new(app: &mut App, payload: ProviderSession) -> Self {
        let source = app
            .world_mut()
            .spawn((
                crate::provider::Source,
                crate::provider::Origin::Native,
                crate::provider::Capability::Unprobed,
                crate::provider::Generation(0),
                AgentId(payload.agent.clone()),
                Name::new(payload.agent_name.clone()),
            ))
            .id();
        let fixture = Self { source, payload };
        fixture.send(app);
        fixture
    }

    fn send(&self, app: &mut App) {
        let generation = app
            .world()
            .get::<crate::provider::Generation>(self.source)
            .unwrap()
            .0
            + 1;
        let operation = app
            .world_mut()
            .spawn((
                crate::provider::Read {
                    generation,
                    wire_id: 0,
                },
                ChildOf(self.source),
                vmux_ecs::OperationBundle::try_new("provider catalog")
                    .unwrap()
                    .running(),
            ))
            .id();
        app.world_mut().entity_mut(self.source).insert((
            crate::provider::Generation(generation),
            vmux_ecs::EntityTarget::<crate::provider::Read>::new(operation),
        ));
        app.world_mut().write_message(crate::provider::Received {
            operation,
            supported: true,
            result: Ok(vec![self.payload.clone()]),
        });
    }
}

#[test]
fn imported_provider_aliases_remain_hidden_without_deleting_entries() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::OperationPlugin, DomainPlugin));
    let _source = ProviderFixture::new(
        &mut app,
        ProviderSession {
            kind: "acp:codex".into(),
            sid: "same".into(),
            agent: "codex".into(),
            name: "External".into(),
            cwd: "/work".into(),
            ..Default::default()
        },
    );
    let create = CreateRequest {
        name: "Managed".into(),
        cwd: "/work".into(),
        agent: Some(AgentId("codex".into())),
        ..Default::default()
    };
    let id = create.id.clone();
    app.world_mut().write_message(create);
    app.update();
    let session = app
        .world_mut()
        .query_filtered::<(Entity, &SessionId), With<Session>>()
        .iter(app.world())
        .find(|(_, found)| *found == &id)
        .unwrap()
        .0;
    app.world_mut().entity_mut(session).insert((
        ProviderKind("acp:codex-acp".into()),
        ProviderSessionId("same".into()),
    ));
    app.update();
    let catalog = snapshot(&mut app);
    assert_eq!(catalog.sessions.len(), 1);
    assert!(catalog.sessions[0].managed);
    assert_eq!(
        app.world_mut()
            .query_filtered::<Entity, With<crate::provider::Entry>>()
            .iter(app.world())
            .count(),
        1
    );
}

#[test]
fn catalog_tracks_session_metadata() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::OperationPlugin, DomainPlugin));
    let request = CreateRequest {
        name: "Task".into(),
        description: "Description".into(),
        cwd: "/tmp/project".into(),
        ..Default::default()
    };
    let id = request.id.clone();
    app.world_mut()
        .resource_mut::<Messages<CreateRequest>>()
        .write(request);
    app.update();

    let catalog = snapshot(&mut app);
    assert_eq!(catalog.sessions.len(), 1);
    assert_eq!(catalog.sessions[0].id, id.0);
    assert_eq!(catalog.sessions[0].name, "Task");
    assert_eq!(catalog.sessions[0].description, "Description");
    assert_eq!(catalog.sessions[0].cwd, "/tmp/project");

    let session = app
        .world_mut()
        .query_filtered::<Entity, With<Session>>()
        .single(app.world())
        .unwrap();
    app.world_mut()
        .entity_mut(session)
        .insert(AgentConversationTitle("Fix session manager".into()));
    app.world_mut()
        .resource_mut::<Messages<SnapshotReceived>>()
        .write(SnapshotReceived {
            session: id.clone(),
            messages: vec![
                Message::user("Make the session manager useful"),
                Message::Assistant {
                    blocks: vec![AssistantBlock::Text(
                        "Added conversation previews and metadata pills".into(),
                    )],
                },
                Message::user("Make it feel more like Linear"),
                Message::Assistant {
                    blocks: vec![AssistantBlock::Text(
                        "Aligned the session list with Linear".into(),
                    )],
                },
            ],
        });
    app.update();

    let catalog = snapshot(&mut app);
    let summary = &catalog.sessions[0];
    assert_eq!(summary.conversation_title, "Fix session manager");
    assert_eq!(summary.last_prompt, "Make it feel more like Linear");
    assert_eq!(summary.last_message, "Aligned the session list with Linear");

    app.world_mut()
        .resource_mut::<Messages<RenameRequest>>()
        .write(RenameRequest {
            id,
            name: "Renamed".into(),
        });
    app.update();

    let catalog = snapshot(&mut app);
    assert_eq!(catalog.sessions[0].name, "Renamed");
    assert_eq!(catalog.sessions[0].conversation_title, "Renamed");
}

#[test]
fn catalog_applies_provider_stage_override_without_importing_the_session() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::OperationPlugin, DomainPlugin));
    let _source_fixture = ProviderFixture::new(
        &mut app,
        ProviderSession {
            kind: "codex".into(),
            sid: "provider-session".into(),
            agent: "codex-cli".into(),
            name: "External task".into(),
            cwd: "/tmp/project".into(),
            updated_at: 10,
            ..Default::default()
        },
    );
    app.update();

    app.world_mut()
        .resource_mut::<Messages<crate::ProviderStageChangeRequest>>()
        .write(crate::ProviderStageChangeRequest {
            kind: ProviderKind("codex".into()),
            id: ProviderSessionId("provider-session".into()),
            stage: StageId("done".into()),
            source_updated_at: 10,
        });
    app.update();

    let catalog = snapshot(&mut app);
    assert_eq!(catalog.sessions.len(), 1);
    assert_eq!(catalog.sessions[0].id, "codex:provider-session");
    assert!(!catalog.sessions[0].managed);
    assert_eq!(catalog.sessions[0].stage, "done");
    assert!(catalog.sessions[0].stage_changed_at > 10);
    let imported = app
        .world_mut()
        .query_filtered::<Entity, With<Session>>()
        .iter(app.world())
        .count();
    assert_eq!(imported, 0);
}

#[test]
fn provider_removal_hides_the_session_across_source_updates() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::OperationPlugin, DomainPlugin));
    let mut source_fixture = ProviderFixture::new(
        &mut app,
        ProviderSession {
            kind: "acp:codex".into(),
            sid: "provider-session".into(),
            agent: "codex".into(),
            name: "External task".into(),
            updated_at: 10,
            ..Default::default()
        },
    );
    app.update();
    assert_eq!(snapshot(&mut app).sessions.len(), 1);

    app.world_mut()
        .resource_mut::<Messages<crate::CleanupRequest>>()
        .write(crate::CleanupRequest {
            sessions: Vec::new(),
            providers: vec![ProviderSessionKey {
                kind: ProviderKind("acp:codex".into()),
                id: ProviderSessionId("provider-session".into()),
            }],
        });
    app.update();
    assert!(snapshot(&mut app).sessions.is_empty());

    source_fixture.payload.updated_at = 20;
    source_fixture.send(&mut app);
    app.update();
    assert!(snapshot(&mut app).sessions.is_empty());
    let removals = app
        .world_mut()
        .query_filtered::<Entity, With<crate::ProviderSessionTombstone>>()
        .iter(app.world())
        .count();
    assert_eq!(removals, 1);
}

#[test]
fn provider_archive_state_is_independent_from_stage_state() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::OperationPlugin, DomainPlugin));
    app.update();
    let mut source_fixture = ProviderFixture::new(
        &mut app,
        ProviderSession {
            kind: "acp:codex".into(),
            sid: "provider-session".into(),
            agent: "codex".into(),
            name: "External task".into(),
            cwd: "/tmp/project".into(),
            updated_at: 10,
            archive: Some(ArchiveState::Archived(20)),
            ..Default::default()
        },
    );
    app.world_mut()
        .resource_mut::<Messages<crate::ProviderStageChangeRequest>>()
        .write(crate::ProviderStageChangeRequest {
            kind: ProviderKind("acp:codex".into()),
            id: ProviderSessionId("provider-session".into()),
            stage: StageId("in_progress".into()),
            source_updated_at: 100,
        });
    app.update();

    let catalog = snapshot(&mut app);
    let session = &catalog.sessions[0];
    assert_eq!(session.stage, "in_progress");
    assert_eq!(session.archived_at, 20);

    source_fixture.payload.archive = Some(ArchiveState::Active(30));
    source_fixture.send(&mut app);
    source_fixture.payload.updated_at = 30;
    source_fixture.send(&mut app);
    app.update();

    let catalog = snapshot(&mut app);
    let session = &catalog.sessions[0];
    assert_eq!(session.stage, "in_progress");
    assert_eq!(session.archived_at, 0);
    assert!(session.stage_changed_at > 30);

    source_fixture.payload.archive = Some(ArchiveState::Active(101));
    source_fixture.send(&mut app);
    app.update();

    let catalog = snapshot(&mut app);
    let session = &catalog.sessions[0];
    assert_eq!(session.stage, "in_progress");
    assert_eq!(session.archived_at, 0);
    assert_eq!(session.stage_changed_at, 101);
}

#[test]
fn provider_archive_override_is_fallback_until_native_state_catches_up() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::OperationPlugin, DomainPlugin));
    let mut source_fixture = ProviderFixture::new(
        &mut app,
        ProviderSession {
            kind: "acp:codex".into(),
            sid: "provider-session".into(),
            agent: "codex".into(),
            name: "External task".into(),
            cwd: "/tmp/project".into(),
            updated_at: 10,
            ..Default::default()
        },
    );
    app.update();

    app.world_mut()
        .resource_mut::<Messages<crate::ProviderArchiveRequest>>()
        .write(crate::ProviderArchiveRequest {
            kind: ProviderKind("acp:codex".into()),
            id: ProviderSessionId("provider-session".into()),
            archived: true,
            source_updated_at: 10,
            native: false,
        });
    app.update();

    let catalog = snapshot(&mut app);
    let archived = &catalog.sessions[0];
    assert!(archived.archived_at > 0);
    assert_eq!(archived.stage, "in_progress");

    let native_updated_at = archived.archived_at + 1;
    source_fixture.payload.archive = Some(ArchiveState::Active(native_updated_at));
    source_fixture.send(&mut app);
    app.update();

    let catalog = snapshot(&mut app);
    let active = &catalog.sessions[0];
    assert_eq!(active.archived_at, 0);
    assert_eq!(active.stage, "in_progress");
}

#[test]
fn provider_activity_after_archive_returns_to_the_default_stage() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::OperationPlugin, DomainPlugin));
    let mut source_fixture = ProviderFixture::new(
        &mut app,
        ProviderSession {
            kind: "acp:codex".into(),
            sid: "provider-session".into(),
            agent: "codex".into(),
            name: "External task".into(),
            cwd: "/tmp/project".into(),
            updated_at: 10,
            ..Default::default()
        },
    );
    app.update();
    app.world_mut()
        .resource_mut::<Messages<crate::ProviderStageChangeRequest>>()
        .write(crate::ProviderStageChangeRequest {
            kind: ProviderKind("acp:codex".into()),
            id: ProviderSessionId("provider-session".into()),
            stage: StageId("done".into()),
            source_updated_at: 10,
        });
    app.update();
    let archived_at = snapshot(&mut app).sessions[0].stage_changed_at;
    source_fixture.payload.updated_at = archived_at + 1;
    source_fixture.send(&mut app);
    app.update();

    let catalog = snapshot(&mut app);
    let session = &catalog.sessions[0];
    assert_eq!(session.stage, "in_progress");
    assert_eq!(session.stage_changed_at, archived_at + 1);

    app.world_mut()
        .resource_mut::<Messages<crate::ProviderStageChangeRequest>>()
        .write(crate::ProviderStageChangeRequest {
            kind: ProviderKind("acp:codex".into()),
            id: ProviderSessionId("provider-session".into()),
            stage: StageId("done".into()),
            source_updated_at: archived_at + 1,
        });
    app.update();

    let catalog = snapshot(&mut app);
    let session = &catalog.sessions[0];
    assert_eq!(session.stage, "done");
    assert!(session.stage_changed_at > archived_at);
}

#[test]
fn legacy_provider_stage_uses_transition_time_as_source_fallback() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::OperationPlugin, DomainPlugin));
    let mut source_fixture = ProviderFixture::new(
        &mut app,
        ProviderSession {
            kind: "acp:codex".into(),
            sid: "provider-session".into(),
            agent: "codex".into(),
            name: "External task".into(),
            cwd: "/tmp/project".into(),
            updated_at: 10,
            ..Default::default()
        },
    );
    app.world_mut().spawn((
        ProviderStage,
        ProviderKind("acp:codex".into()),
        ProviderSessionId("provider-session".into()),
        Stage(StageId("done".into())),
        StageChangedAt(20),
        SourceUpdatedAt(0),
    ));
    app.update();

    let catalog = snapshot(&mut app);
    let session = &catalog.sessions[0];
    assert_eq!(session.stage, "done");
    assert_eq!(session.stage_changed_at, 20);

    source_fixture.payload.updated_at = 21;
    source_fixture.send(&mut app);
    app.update();

    let catalog = snapshot(&mut app);
    let session = &catalog.sessions[0];
    assert_eq!(session.stage, "in_progress");
    assert_eq!(session.stage_changed_at, 21);
}

#[test]
fn provider_source_timestamp_remains_authoritative() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::OperationPlugin, DomainPlugin));
    let _source_fixture = ProviderFixture::new(
        &mut app,
        ProviderSession {
            kind: "acp:codex".into(),
            sid: "provider-session".into(),
            agent: "codex".into(),
            name: "External task".into(),
            cwd: "/tmp/project".into(),
            updated_at: 150,
            ..Default::default()
        },
    );
    app.world_mut().spawn((
        ProviderStage,
        ProviderKind("acp:codex".into()),
        ProviderSessionId("provider-session".into()),
        Stage(StageId("done".into())),
        StageChangedAt(200),
        SourceUpdatedAt(100),
    ));
    app.update();

    let catalog = snapshot(&mut app);
    let session = &catalog.sessions[0];
    assert_eq!(session.stage, "in_progress");
    assert_eq!(session.stage_changed_at, 150);
}

#[test]
#[cfg(feature = "app")]
fn legacy_session_without_task_components_remains_in_catalog() {
    let store = r#"(
  resources: {},
  entities: {
1: (
  components: {
    "bevy_ecs::name::Name": "Task",
    "vmux_ecs::SessionId": ("session-1"),
    "vmux_history::CreatedAt": (1),
    "vmux_history::LastActivatedAt": (2),
    "vmux_session::Session": (),
    "vmux_session::Stage": (("in_progress")),
    "vmux_session::StageChangedAt": (1),
  },
),
  },
)"#;
    let mut app = App::new();
    app.add_plugins((TimePlugin, AssetPlugin::default()))
        .add_plugins((
            vmux_ecs::PrimitivesPlugin,
            vmux_ecs::OperationPlugin,
            DomainPlugin,
        ));
    app.update();
    LoadWorldSnapshot::<With<UnloadEntity>>::from((PathBuf::from("legacy.ron"), store.to_string()))
        .apply(app.world_mut())
        .unwrap();

    app.update();

    let catalog = snapshot(&mut app);
    assert_eq!(catalog.sessions.len(), 1);
    assert_eq!(catalog.sessions[0].id, "session-1");
    assert_eq!(catalog.sessions[0].cwd, "");
    assert_eq!(catalog.sessions[0].description, "");
}
