use std::collections::HashMap;
use std::path::PathBuf;
use std::time::Instant;

use super::*;
use bevy_ecs::system::{RunSystemOnce, SystemState};
use moonshine_save::prelude::Save;
use vmux_api::open_target::OpenTarget;
use vmux_ecs::{ArchivedAt, EntityTarget, OperationState};

use crate::{AgentId, ArchiveState, ProviderKind, ProviderSession, ProviderSessionId, Session};

struct Fixture {
    app: App,
    source: Entity,
}

impl Fixture {
    fn new() -> Self {
        Self::with_plugins((vmux_ecs::OperationPlugin, ProviderPlugin))
    }

    fn with_domain() -> Self {
        Self::with_plugins((vmux_ecs::OperationPlugin, crate::DomainPlugin))
    }

    fn with_plugins<M>(plugins: impl bevy_app::Plugins<M>) -> Self {
        let mut app = App::new();
        app.add_plugins(plugins);
        let source = app
            .world_mut()
            .spawn((
                Source,
                Origin::Native,
                AgentId("test".into()),
                Generation(1),
                Capability::Unprobed,
            ))
            .id();
        Self { app, source }
    }

    fn read(&mut self, generation: u64) -> Entity {
        let operation = self
            .app
            .world_mut()
            .spawn((
                Read {
                    generation,
                    wire_id: 1,
                },
                OperationState::Running,
                ChildOf(self.source),
            ))
            .id();
        self.app
            .world_mut()
            .entity_mut(self.source)
            .insert((Generation(generation), EntityTarget::<Read>::new(operation)));
        operation
    }

    fn receive(&mut self, operation: Entity, result: Result<Vec<ProviderSession>, String>) {
        self.app.world_mut().write_message(Received {
            operation,
            supported: true,
            result,
        });
        self.app.update();
    }

    fn names(&mut self) -> Vec<String> {
        self.app
            .world_mut()
            .query_filtered::<&Name, With<Entry>>()
            .iter(self.app.world())
            .map(|name| name.as_str().to_string())
            .collect()
    }
}

#[test]
fn queued_catalog_receipts_adopt_each_read_once() {
    let mut fixture = Fixture::new();
    let operation = fixture.read(1);
    for name in ["accepted", "duplicate"] {
        fixture.app.world_mut().write_message(Received {
            operation,
            supported: true,
            result: Ok(vec![ProviderSession {
                kind: "native:test".into(),
                sid: "id".into(),
                name: name.into(),
                ..Default::default()
            }]),
        });
    }
    fixture.app.update();
    assert_eq!(fixture.names(), ["accepted"]);
}

#[test]
fn queued_imports_share_one_operation_and_keep_the_last_destination() {
    let cwd = vmux_test::TestTempDir::new("vmux-session-provider").unwrap();
    let mut fixture = Fixture::with_domain();
    let read = fixture.read(1);
    fixture.receive(
        read,
        Ok(vec![ProviderSession {
            kind: "native:test".into(),
            sid: "id".into(),
            name: "Imported".into(),
            cwd: cwd.path().to_string_lossy().into_owned(),
            ..Default::default()
        }]),
    );
    let entry = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<Entry>>()
        .single(fixture.app.world())
        .unwrap();
    let mut last = None;
    for _ in 0..2 {
        let stack = fixture.app.world_mut().spawn_empty().id();
        let origin = fixture.app.world_mut().spawn(ChildOf(stack)).id();
        let destination = Destination {
            origin,
            stack,
            pane: None,
            space: None,
            window: None,
            open: OpenTarget::InNewStack,
        };
        fixture.app.world_mut().write_message(ImportRequested {
            entry,
            agent: AgentId("test".into()),
            destination,
        });
        last = Some(destination);
    }
    fixture.app.update();
    let operations = fixture
        .app
        .world_mut()
        .query_filtered::<&Destination, With<Import>>()
        .iter(fixture.app.world())
        .copied()
        .collect::<Vec<_>>();
    assert_eq!(operations, [last.unwrap()]);
    let sessions = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<Session>>()
        .iter(fixture.app.world())
        .count();
    assert_eq!(sessions, 1);
}

#[test]
fn queued_archive_receipts_keep_the_newest_observation_across_sources() {
    let mut fixture = Fixture::new();
    let read = fixture.read(1);
    fixture.receive(
        read,
        Ok(vec![ProviderSession {
            kind: "native:test".into(),
            sid: "id".into(),
            name: "Imported".into(),
            ..Default::default()
        }]),
    );
    let other = fixture
        .app
        .world_mut()
        .spawn((
            Source,
            Origin::Acp,
            AgentId("test".into()),
            Generation(1),
            Capability::Supported,
        ))
        .id();
    for (source, state) in [
        (fixture.source, ArchiveState::Active(200)),
        (other, ArchiveState::Archived(100)),
    ] {
        let operation = fixture
            .app
            .world_mut()
            .spawn((
                ArchiveRead { generation: 1 },
                OperationState::Running,
                EntityTarget::<Source>::new(source),
            ))
            .id();
        fixture
            .app
            .world_mut()
            .entity_mut(source)
            .insert(EntityTarget::<ArchiveRead>::new(operation));
        fixture.app.world_mut().write_message(ArchivesReceived {
            operation,
            result: Ok(Some(HashMap::from([("id".into(), state)]))),
        });
    }
    fixture.app.update();
    let archives = fixture
        .app
        .world_mut()
        .query_filtered::<(&ArchiveObservedAt, Option<&ArchivedAt>), With<Entry>>()
        .iter(fixture.app.world())
        .map(|(at, archived)| (at.0, archived.map(|at| at.0)))
        .collect::<Vec<_>>();
    assert_eq!(archives, [(200, None)]);
}

#[test]
fn alias_resolution_stays_within_the_agent_family() {
    let mut fixture = Fixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.source)
        .insert((Origin::Acp, AgentId("claude-code".into())));
    let read = fixture.read(1);
    fixture.receive(
        read,
        Ok(vec![ProviderSession {
            kind: "acp:claude-code".into(),
            sid: "shared-id".into(),
            agent: "claude-code".into(),
            name: "Original task".into(),
            cwd: "/work".into(),
            ..Default::default()
        }]),
    );
    let resolved = fixture
        .app
        .world_mut()
        .run_system_once(|entries: Entries| {
            (
                entries
                    .resolve("acp:claude", "shared-id")
                    .map(|entry| entry.kind.0.clone()),
                entries
                    .resolve("acp:codex", "shared-id")
                    .map(|entry| entry.kind.0.clone()),
            )
        })
        .unwrap();
    assert_eq!(resolved, (Some("acp:claude-code".into()), None));
}

#[test]
fn primary_acp_entries_associate_without_a_native_catalog() {
    let mut fixture = Fixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.source)
        .insert(Origin::Acp);
    let read = fixture.read(1);
    fixture.receive(
        read,
        Ok(vec![ProviderSession {
            kind: "acp:test".into(),
            sid: "live-id".into(),
            name: "Primary".into(),
            cwd: "/work".into(),
            created_at: 100,
            ..Default::default()
        }]),
    );
    let associated = fixture
        .app
        .world_mut()
        .run_system_once(|entries: Entries| {
            entries
                .association("test", "live-id", "unrelated", "/different", 0)
                .map(|entry| entry.kind.0.clone())
        })
        .unwrap();
    assert_eq!(associated.as_deref(), Some("acp:test"));
}

#[test]
fn native_import_requires_every_acp_source_to_be_unsupported() {
    for capability in [
        Capability::Unprobed,
        Capability::Pending,
        Capability::Failed,
        Capability::Supported,
        Capability::Unsupported,
    ] {
        let cwd = vmux_test::TestTempDir::new("vmux-session-provider").unwrap();
        let mut fixture = Fixture::with_domain();
        let read = fixture.read(1);
        fixture.receive(
            read,
            Ok(vec![ProviderSession {
                kind: "acp:test".into(),
                sid: "id".into(),
                name: "Imported".into(),
                cwd: cwd.path().to_string_lossy().into_owned(),
                ..Default::default()
            }]),
        );
        let entry = fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<Entry>>()
            .single(fixture.app.world())
            .unwrap();
        fixture.app.world_mut().spawn((
            Source,
            Origin::Acp,
            AgentId("test".into()),
            capability,
            Generation(1),
        ));
        let stack = fixture.app.world_mut().spawn_empty().id();
        let origin = fixture.app.world_mut().spawn(ChildOf(stack)).id();
        fixture.app.world_mut().write_message(ImportRequested {
            entry,
            agent: AgentId("test".into()),
            destination: Destination {
                origin,
                stack,
                pane: None,
                space: None,
                window: None,
                open: OpenTarget::InNewStack,
            },
        });
        fixture.app.update();
        let sessions = fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<Session>>()
            .iter(fixture.app.world())
            .count();
        assert_eq!(
            sessions,
            usize::from(capability == Capability::Unsupported),
            "{capability:?}"
        );
    }
}

#[test]
fn queued_import_creation_refuses_cancellation_and_invalidated_leases() {
    for interruption in ["cancel", "source", "generation", "destination"] {
        let cwd = vmux_test::TestTempDir::new("vmux-session-provider").unwrap();
        let mut fixture = Fixture::with_domain();
        let read = fixture.read(1);
        fixture.receive(
            read,
            Ok(vec![ProviderSession {
                kind: "acp:test".into(),
                sid: "id".into(),
                name: "Imported".into(),
                cwd: cwd.path().to_string_lossy().into_owned(),
                created_at: 10,
                updated_at: 20,
                ..Default::default()
            }]),
        );
        let entry = fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<Entry>>()
            .single(fixture.app.world())
            .unwrap();
        let stack = fixture.app.world_mut().spawn_empty().id();
        let origin = fixture.app.world_mut().spawn(ChildOf(stack)).id();
        let source = fixture.source;
        fixture.app.add_systems(
            Update,
            (move |mut operations: Query<&mut OperationState, With<Import>>,
                   mut generations: Query<&mut Generation, With<Source>>,
                   mut commands: Commands| {
                match interruption {
                    "cancel" => {
                        for mut state in &mut operations {
                            *state = OperationState::Canceled;
                        }
                    }
                    "source" => {
                        if generations.get(source).is_ok() {
                            commands.entity(source).despawn();
                        }
                    }
                    "generation" => {
                        if let Ok(mut generation) = generations.get_mut(source) {
                            generation.0 += 1;
                        }
                    }
                    "destination" => {
                        commands.entity(stack).despawn();
                    }
                    _ => unreachable!(),
                }
            })
            .after(crate::mutation::ReceiveSet)
            .before(crate::mutation::CommitSet),
        );
        fixture.app.world_mut().write_message(ImportRequested {
            entry,
            agent: AgentId("test".into()),
            destination: Destination {
                origin,
                stack,
                pane: None,
                space: None,
                window: None,
                open: OpenTarget::InNewStack,
            },
        });
        fixture.app.update();
        assert_eq!(
            fixture
                .app
                .world_mut()
                .query_filtered::<Entity, With<Session>>()
                .iter(fixture.app.world())
                .count(),
            0,
            "{interruption}"
        );
        let rejected = fixture
            .app
            .world_mut()
            .resource_mut::<Messages<crate::mutation::Rejected>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(rejected.len(), 1, "{interruption}");
        assert_eq!(
            rejected[0].reason,
            crate::mutation::Rejection::Canceled,
            "{interruption}"
        );
    }
}

#[test]
fn native_lookup_results_preserve_canonical_metadata_and_keep_the_latest_identity() {
    let mut fixture = Fixture::new();
    let operation = fixture.read(1);
    fixture.receive(
        operation,
        Ok(vec![
            ProviderSession {
                kind: "native:test".into(),
                sid: "id".into(),
                name: "old".into(),
                updated_at: 1,
                ..Default::default()
            },
            ProviderSession {
                kind: "native:test".into(),
                sid: "id".into(),
                name: "current".into(),
                cwd: "/work".into(),
                created_at: 10,
                updated_at: 20,
                archive: Some(ArchiveState::Archived(20)),
                ..Default::default()
            },
        ]),
    );
    assert_eq!(fixture.names(), ["current"]);
    let operation = fixture.read(2);
    fixture.receive(
        operation,
        Ok(vec![ProviderSession {
            kind: "native:test".into(),
            sid: "id".into(),
            name: "new title".into(),
            updated_at: 30,
            ..Default::default()
        }]),
    );
    let observed = fixture
        .app
        .world_mut()
        .run_system_once(|entries: Entries| {
            let record = entries.get("native:test", "id").unwrap();
            (
                record.name.as_str().to_string(),
                record.cwd.0.clone(),
                record.created_at.0,
                record.archived_at.map(|at| at.0),
            )
        })
        .unwrap();
    assert_eq!(
        observed,
        ("new title".into(), PathBuf::from("/work"), 10, Some(20))
    );
}

#[test]
fn completed_archive_writes_win_over_older_catalog_and_archive_reads() {
    let mut fixture = Fixture::new();
    let operation = fixture.read(1);
    fixture.receive(
        operation,
        Ok(vec![ProviderSession {
            kind: "native:test".into(),
            sid: "id".into(),
            name: "old title".into(),
            archive: Some(ArchiveState::Active(100)),
            ..Default::default()
        }]),
    );
    let operation = fixture.read(2);
    let started_at = Instant::now();
    fixture
        .app
        .world_mut()
        .entity_mut(operation)
        .insert(Started(started_at));
    let archive_read = fixture
        .app
        .world_mut()
        .spawn((
            ArchiveRead { generation: 2 },
            Started(started_at),
            OperationState::Running,
            EntityTarget::<Source>::new(fixture.source),
        ))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.source)
        .insert(EntityTarget::<ArchiveRead>::new(archive_read));
    let write = fixture
        .app
        .world_mut()
        .spawn((
            ArchiveWrite {
                archived: true,
                revision: 1,
            },
            OperationState::Running,
            ProviderKind("acp:test".into()),
            ProviderSessionId("id".into()),
            EntityTarget::<Source>::new(fixture.source),
        ))
        .id();
    fixture.app.world_mut().write_message(ArchiveWritten {
        operation: write,
        state: ArchiveState::Archived(300),
    });
    fixture.app.update();
    fixture.app.world_mut().write_message(ArchivesReceived {
        operation: archive_read,
        result: Ok(Some(HashMap::from([(
            "id".into(),
            ArchiveState::Active(300),
        )]))),
    });
    fixture.receive(
        operation,
        Ok(vec![ProviderSession {
            kind: "native:test".into(),
            sid: "id".into(),
            name: "new title".into(),
            archive: Some(ArchiveState::Active(300)),
            ..Default::default()
        }]),
    );
    let archived = fixture
        .app
        .world_mut()
        .run_system_once(|entries: Entries| {
            entries
                .get("native:test", "id")
                .unwrap()
                .archived_at
                .map(|at| at.0)
        })
        .unwrap();
    assert_eq!(archived, Some(300));
    assert_eq!(fixture.names(), ["new title"]);
    let fresh = fixture
        .app
        .world_mut()
        .spawn((
            ArchiveRead { generation: 2 },
            Started(Instant::now()),
            OperationState::Running,
            EntityTarget::<Source>::new(fixture.source),
        ))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.source)
        .insert(EntityTarget::<ArchiveRead>::new(fresh));
    fixture.app.world_mut().write_message(ArchivesReceived {
        operation: fresh,
        result: Ok(Some(HashMap::from([(
            "id".into(),
            ArchiveState::Active(400),
        )]))),
    });
    fixture.app.update();
    let archived = fixture
        .app
        .world_mut()
        .run_system_once(|entries: Entries| {
            entries
                .get("native:test", "id")
                .unwrap()
                .archived_at
                .is_some()
        })
        .unwrap();
    assert!(!archived);
}

#[test]
fn late_archive_completion_cannot_clear_the_current_request() {
    let mut fixture = Fixture::new();
    let old = fixture
        .app
        .world_mut()
        .spawn((
            ArchiveRead { generation: 1 },
            Started(Instant::now()),
            OperationState::Running,
            EntityTarget::<Source>::new(fixture.source),
        ))
        .id();
    let current = fixture
        .app
        .world_mut()
        .spawn((
            ArchiveRead { generation: 1 },
            Started(Instant::now()),
            OperationState::Running,
            EntityTarget::<Source>::new(fixture.source),
        ))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.source)
        .insert(EntityTarget::<ArchiveRead>::new(current));
    fixture.app.world_mut().write_message(ArchivesReceived {
        operation: old,
        result: Ok(None),
    });
    fixture.app.update();
    assert_eq!(
        vmux_ecs::EntityTargetOps(
            *fixture
                .app
                .world()
                .get::<EntityTarget<ArchiveRead>>(fixture.source)
                .unwrap()
        )
        .entity(),
        current
    );
    assert_eq!(
        fixture.app.world().get::<OperationState>(current),
        Some(&OperationState::Running)
    );
    assert_eq!(
        fixture.app.world().get::<OperationState>(old),
        Some(&OperationState::Canceled)
    );
}

#[test]
fn removing_entries_and_sources_invalidates_the_catalog_projection() {
    let mut fixture = Fixture::new();
    let mut observed = SystemState::<Entries>::new(fixture.app.world_mut());
    let operation = fixture.read(1);
    fixture.receive(
        operation,
        Ok(vec![ProviderSession {
            kind: "native:test".into(),
            sid: "id".into(),
            agent: "test".into(),
            name: "visible".into(),
            ..Default::default()
        }]),
    );
    assert!(
        observed
            .get_mut(fixture.app.world_mut())
            .unwrap()
            .is_changed()
    );
    fixture.app.update();
    assert!(
        !observed
            .get_mut(fixture.app.world_mut())
            .unwrap()
            .is_changed()
    );
    let entry = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<Entry>>()
        .single(fixture.app.world())
        .unwrap();
    fixture.app.world_mut().despawn(entry);
    fixture.app.update();
    assert!(
        observed
            .get_mut(fixture.app.world_mut())
            .unwrap()
            .is_changed()
    );
    assert!(fixture.names().is_empty());
    fixture.app.world_mut().despawn(fixture.source);
    fixture.app.update();
    assert!(
        observed
            .get_mut(fixture.app.world_mut())
            .unwrap()
            .is_changed()
    );
    fixture.app.update();
    assert!(
        !observed
            .get_mut(fixture.app.world_mut())
            .unwrap()
            .is_changed()
    );
}

#[test]
fn a_pending_provider_does_not_hide_another_completed_source() {
    let mut fixture = Fixture::new();
    let operation = fixture.read(1);
    fixture.receive(
        operation,
        Ok(vec![ProviderSession {
            kind: "native:test".into(),
            sid: "ready".into(),
            agent: "test".into(),
            name: "ready".into(),
            ..Default::default()
        }]),
    );
    fixture.app.world_mut().spawn((
        Source,
        Origin::Acp,
        AgentId("different".into()),
        Capability::Pending,
    ));
    let (loading, selected) = fixture
        .app
        .world_mut()
        .run_system_once(|entries: Entries| (entries.loading(), entries.selected().len()))
        .unwrap();
    assert!(loading);
    assert_eq!(selected, 1);
}

#[test]
fn canonical_query_retains_hidden_entries_and_requires_explicit_fallback() {
    let mut fixture = Fixture::new();
    let read = fixture.read(1);
    fixture.receive(
        read,
        Ok(vec![ProviderSession {
            kind: "native:test".into(),
            sid: "id".into(),
            agent: "test".into(),
            name: "native".into(),
            ..Default::default()
        }]),
    );
    let acp = fixture
        .app
        .world_mut()
        .spawn((
            Source,
            Origin::Acp,
            AgentId("test".into()),
            Capability::Pending,
            Generation(1),
        ))
        .id();
    for (capability, visible) in [
        (Capability::Pending, false),
        (Capability::Failed, false),
        (Capability::Supported, false),
        (Capability::Unsupported, true),
    ] {
        fixture.app.world_mut().entity_mut(acp).insert(capability);
        let (selected, retained) = fixture
            .app
            .world_mut()
            .run_system_once(|entries: Entries| {
                (
                    entries.selected().len(),
                    entries.get("native:test", "id").is_some(),
                )
            })
            .unwrap();
        assert_eq!(selected, usize::from(visible));
        assert!(retained);
    }
    fixture.app.world_mut().despawn(acp);
    let selected = fixture
        .app
        .world_mut()
        .run_system_once(|entries: Entries| entries.selected().len())
        .unwrap();
    assert_eq!(selected, 1);
}

#[test]
fn accepted_source_results_update_entities_and_failures_keep_previous_entries() {
    let mut fixture = Fixture::new();
    let first = fixture.read(1);
    fixture.receive(
        first,
        Ok(vec![ProviderSession {
            kind: "native:test".into(),
            sid: "id".into(),
            name: "first".into(),
            ..Default::default()
        }]),
    );
    let entity = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<Entry>>()
        .single(fixture.app.world())
        .unwrap();
    let current = fixture.read(2);
    fixture.receive(
        first,
        Ok(vec![ProviderSession {
            kind: "native:test".into(),
            sid: "id".into(),
            name: "stale".into(),
            ..Default::default()
        }]),
    );
    assert_eq!(fixture.names(), ["first"]);
    fixture.receive(current, Err("offline".into()));
    assert_eq!(fixture.names(), ["first"]);
    let current = fixture.read(3);
    fixture.receive(
        current,
        Ok(vec![ProviderSession {
            kind: "native:test".into(),
            sid: "id".into(),
            name: "updated".into(),
            ..Default::default()
        }]),
    );
    assert_eq!(fixture.names(), ["updated"]);
    assert!(fixture.app.world().get::<Entry>(entity).is_some());
    assert!(fixture.app.world().get::<Save>(entity).is_none());
}
