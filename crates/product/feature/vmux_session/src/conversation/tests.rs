use super::*;
use bevy_app::TaskPoolPlugin;
use bevy_asset::AssetPlugin;
use bevy_ecs::system::RunSystemOnce;
use moonshine_save::prelude::Save;
use moonshine_save::prelude::{LoadWorld, SaveWorld, TriggerLoad, TriggerSave};
use vmux_api::session::AssistantBlock;
use vmux_api::session::{ClientOpId, ConversationEvent as SerializedEvent, EventId, Message};
use vmux_ecs::{CreatedAt, IdentityIndex};

#[test]
fn read_lifecycle_children_do_not_rewrite_the_transcript_cache() {
    let observed = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let writes = observed.clone();
    let mut app = App::new();
    app.add_plugins(crate::history::HistoryPlugin).add_systems(
        PostUpdate,
        move |changed: Query<Entity, Changed<TranscriptCache>>| {
            writes.fetch_add(changed.iter().count(), std::sync::atomic::Ordering::SeqCst);
        },
    );
    let session = app
        .world_mut()
        .spawn((
            Session,
            SessionId::new("cache"),
            ProviderKind("native".into()),
            ProviderSessionId("source".into()),
        ))
        .id();
    app.world_mut().write_message(SnapshotReceived {
        session: SessionId::new("cache"),
        messages: vec![Message::user("first")],
    });
    app.update();
    assert_eq!(observed.swap(0, std::sync::atomic::Ordering::SeqCst), 1);
    let read = app
        .world_mut()
        .run_system_once(move |versions: Versions| versions.capture(session, false))
        .unwrap()
        .unwrap();
    let operation = app.world_mut().spawn((read, ChildOf(session))).id();
    app.update();
    assert_eq!(observed.load(std::sync::atomic::Ordering::SeqCst), 0);
    app.world_mut().despawn(operation);
    app.update();
    assert_eq!(observed.load(std::sync::atomic::Ordering::SeqCst), 0);
    app.world_mut().write_message(ConversationAppendReceived {
        session: SessionId::new("cache"),
        messages: vec![Message::user("next")],
    });
    app.update();
    assert_eq!(observed.load(std::sync::atomic::Ordering::SeqCst), 1);
}

#[test]
fn a_session_created_with_its_first_message_is_materialized_in_one_update() {
    let mut app = App::new();
    app.add_plugins((vmux_ecs::OperationPlugin, crate::DomainPlugin));
    let request = crate::CreateRequest::new("Task", "", std::path::PathBuf::from("/tmp"), None);
    let id = request.id.clone();
    app.world_mut().write_message(request);
    let messages = vec![Message::user("first message")];
    app.world_mut().write_message(ConversationAppendReceived {
        session: id.clone(),
        messages: messages.clone(),
    });

    app.update();

    let session = (app.world().resource::<IdentityIndex<SessionId, Session>>())
        .identities
        .entity(&id)
        .unwrap()
        .unwrap();
    let transcript = app
        .world_mut()
        .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
        .unwrap();
    assert_eq!(transcript.messages, messages);
}

#[test]
fn duplicate_session_ids_refuse_events_and_recover_after_removal() {
    let mut app = App::new();
    app.add_plugins(crate::history::HistoryPlugin);
    let id = SessionId("shared".into());
    let first = app.world_mut().spawn((Session, id.clone())).id();
    let duplicate = app.world_mut().spawn((Session, id.clone())).id();
    app.world_mut().write_message(ConversationAppendReceived {
        session: id.clone(),
        messages: vec![Message::user("ambiguous")],
    });
    app.update();
    assert!(
        app.world_mut()
            .query_filtered::<Entity, With<ConversationEvent>>()
            .iter(app.world())
            .next()
            .is_none()
    );

    app.world_mut().despawn(duplicate);
    let messages = vec![Message::user("resolved")];
    app.world_mut().write_message(ConversationAppendReceived {
        session: id,
        messages: messages.clone(),
    });
    app.update();
    let transcript = app
        .world_mut()
        .run_system_once(move |transcripts: Transcripts| transcripts.get(first))
        .unwrap();
    assert_eq!(transcript.messages, messages);
}

#[test]
fn saved_history_is_available_before_replay_and_replaced_without_duplicates() {
    let dir = vmux_test::TestTempDir::new("vmux-session-conv").unwrap();
    let path = dir.path().join("conversation.ron");
    let id = SessionId("saved-session".into());
    let messages = vec![
        Message::user("history"),
        Message::Assistant {
            blocks: vec![AssistantBlock::Text("answer".into())],
        },
    ];
    let mut source = App::new();
    source
        .add_plugins((
            TaskPoolPlugin::default(),
            AssetPlugin::default(),
            vmux_ecs::PrimitivesPlugin,
            crate::history::HistoryPlugin,
            WorkspaceStoredPlugin::<Session>::default(),
            WorkspaceStoredPlugin::<SessionId>::default(),
            WorkspaceStoredPlugin::<CreatedAt>::default(),
        ))
        .add_observer(moonshine_save::save::save_on_default_event);
    let session = source.world_mut().spawn((Session, id.clone())).id();
    source.world_mut().write_message(SnapshotReceived {
        session: id.clone(),
        messages: messages.clone(),
    });
    source.update();
    let original = source
        .world_mut()
        .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
        .unwrap();
    let registry = source
        .world()
        .resource::<bevy_ecs::reflect::AppTypeRegistry>()
        .read();
    let filter = vmux_contract::store::WorkspaceStored::filter(&registry)
        .allow::<Save>()
        .allow::<ChildOf>()
        .allow::<Children>()
        .allow::<Name>();
    drop(registry);
    let mut save = SaveWorld::default_into_file(path.clone());
    save.components = filter;
    source.world_mut().commands().trigger_save(save);
    source.update();
    assert!(path.exists());
    let mut restored = App::new();
    restored
        .add_plugins((
            TaskPoolPlugin::default(),
            AssetPlugin::default(),
            vmux_ecs::PrimitivesPlugin,
            crate::history::HistoryPlugin,
            WorkspaceStoredPlugin::<Session>::default(),
            WorkspaceStoredPlugin::<SessionId>::default(),
            WorkspaceStoredPlugin::<CreatedAt>::default(),
        ))
        .add_observer(moonshine_save::load::load_on_default_event);
    restored.update();
    restored
        .world_mut()
        .commands()
        .trigger_load(LoadWorld::default_from_file(path));
    restored.update();
    let session = restored
        .world_mut()
        .query_filtered::<Entity, With<Session>>()
        .single(restored.world())
        .unwrap();
    let history = restored
        .world_mut()
        .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
        .unwrap();
    assert_eq!(history.messages, messages);
    assert_eq!(history.created_at, original.created_at);
    let replacement = vec![Message::user("replayed")];
    restored.world_mut().write_message(SnapshotReceived {
        session: id,
        messages: replacement.clone(),
    });
    restored.update();
    let history = restored
        .world_mut()
        .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
        .unwrap();
    assert_eq!(history.messages, replacement);
}

#[test]
fn snapshot_materializes_ordered_events_under_session() {
    let mut app = App::new();
    app.add_plugins(crate::history::HistoryPlugin);
    let session = app
        .world_mut()
        .spawn((Session, SessionId("session-1".into())))
        .id();
    app.update();
    app.world_mut()
        .resource_mut::<Messages<SnapshotReceived>>()
        .write(SnapshotReceived {
            session: SessionId("session-1".into()),
            messages: vec![
                Message::user("hello"),
                Message::Assistant {
                    blocks: vec![AssistantBlock::Text("again".into())],
                },
            ],
        });

    app.update();

    let transcript = app
        .world_mut()
        .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
        .unwrap();
    assert_eq!(transcript.messages.len(), 2);
    assert_eq!(transcript.created_at.len(), 2);
    let mut identities = app
        .world_mut()
        .query_filtered::<&EventIdentity, With<ConversationEvent>>()
        .iter(app.world())
        .cloned()
        .collect::<Vec<_>>();
    identities.sort_by_key(|identity| identity.sequence);
    assert_eq!(identities[1].reply_to, Some(identities[0].event_id.clone()));
}

#[test]
fn a_large_repeated_snapshot_finishes_in_one_update_and_replays_without_duplicates() {
    let mut app = App::new();
    app.add_plugins(crate::history::HistoryPlugin);
    let id = SessionId("large-replay".into());
    let session = app.world_mut().spawn((Session, id.clone())).id();
    let mut messages = Vec::new();
    for _ in 0..512 {
        messages.push(Message::user("repeat"));
        messages.push(Message::Assistant {
            blocks: vec![AssistantBlock::Text("same answer".into())],
        });
    }
    app.world_mut().write_message(SnapshotReceived {
        session: id.clone(),
        messages: messages.clone(),
    });
    app.update();
    let initial = app
        .world_mut()
        .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
        .unwrap();
    assert_eq!(initial.messages, messages);
    app.world_mut().write_message(SnapshotReceived {
        session: id,
        messages: messages.clone(),
    });
    app.update();
    let replayed = app
        .world_mut()
        .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
        .unwrap();
    assert_eq!(replayed.messages, messages);
    assert_eq!(replayed.event_ids, initial.event_ids);
}

#[test]
fn agent_added_after_session_gets_a_member() {
    let mut app = App::new();
    app.add_plugins(crate::history::HistoryPlugin);
    let session = app
        .world_mut()
        .spawn((Session, SessionId("session-1".into())))
        .id();
    app.update();

    app.world_mut()
        .entity_mut(session)
        .insert(AgentId("codex".into()));
    app.update();

    let members = app
        .world()
        .get::<Children>(session)
        .unwrap()
        .iter()
        .filter_map(|child| {
            Some((
                app.world().get::<MemberKind>(child)?,
                app.world().get::<Name>(child)?,
            ))
        })
        .collect::<Vec<_>>();
    assert_eq!(members.len(), 2);
    assert!(members.iter().any(|(kind, _)| **kind == MemberKind::Human));
    assert!(
        members
            .iter()
            .any(|member| { *member.0 == MemberKind::Agent && member.1.as_str() == "codex" })
    );
}

#[test]
fn committed_operation_replaces_the_pending_client_operation() {
    let mut app = App::new();
    app.add_plugins(crate::history::HistoryPlugin);
    let session_id = SessionId("session-1".into());
    let session = app.world_mut().spawn((Session, session_id.clone())).id();
    let client_op_id = ClientOpId::new("op-1");
    let pending = app
        .world_mut()
        .spawn((
            ConversationEvent,
            MaterializedEvent,
            EventIdentity {
                event_id: EventId::new("pending-1"),
                actor_id: MemberId::local(&session_id),
                client_op_id: Some(client_op_id.clone()),
                sequence: 0,
                reply_to: None,
            },
            CreatedAt(1),
            MessageContent(Message::user("draft")),
            MessageDelivery::Pending,
            ChildOf(session),
        ))
        .id();
    app.update();
    app.world_mut()
        .resource_mut::<Messages<OperationCommitted>>()
        .write(OperationCommitted(SerializedEvent {
            event_id: EventId::new("event-1"),
            session_id,
            actor_id: MemberId::new("member-1"),
            client_op_id: Some(client_op_id),
            server_seq: 1,
            created_at_ms: 2,
            reply_to: None,
            message: Message::user("committed"),
        }));

    app.update();

    assert_eq!(
        app.world().get::<MessageContent>(pending),
        Some(&MessageContent(Message::user("committed")))
    );
    assert_eq!(
        app.world().get::<MessageDelivery>(pending),
        Some(&MessageDelivery::Committed)
    );
    let count = app
        .world_mut()
        .query_filtered::<Entity, With<ConversationEvent>>()
        .iter(app.world())
        .count();
    assert_eq!(count, 1);
}

#[test]
fn snapshot_does_not_remove_operation_events() {
    let mut app = App::new();
    app.add_plugins(crate::history::HistoryPlugin);
    let session_id = SessionId("session-1".into());
    let session = app.world_mut().spawn((Session, session_id.clone())).id();
    app.world_mut()
        .resource_mut::<Messages<OperationCommitted>>()
        .write(OperationCommitted(SerializedEvent {
            event_id: EventId::new("operation-1"),
            session_id: session_id.clone(),
            actor_id: MemberId::local(&session_id),
            client_op_id: Some(ClientOpId::new("op-1")),
            server_seq: 1,
            created_at_ms: 10,
            reply_to: None,
            message: Message::user("operation"),
        }));
    app.update();
    app.world_mut()
        .resource_mut::<Messages<SnapshotReceived>>()
        .write(SnapshotReceived {
            session: session_id,
            messages: Vec::new(),
        });

    app.update();

    let transcript = app
        .world_mut()
        .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
        .unwrap();
    assert_eq!(transcript.messages, vec![Message::user("operation")]);
}

#[test]
fn append_preserves_the_snapshot_and_orders_new_messages() {
    let mut app = App::new();
    app.add_plugins(crate::history::HistoryPlugin);
    let session_id = SessionId("session-1".into());
    let session = app.world_mut().spawn((Session, session_id.clone())).id();
    app.world_mut()
        .resource_mut::<Messages<SnapshotReceived>>()
        .write(SnapshotReceived {
            session: session_id.clone(),
            messages: vec![Message::user("first")],
        });
    app.update();
    app.world_mut()
        .resource_mut::<Messages<ConversationAppendReceived>>()
        .write(ConversationAppendReceived {
            session: session_id,
            messages: vec![
                Message::Assistant {
                    blocks: vec![AssistantBlock::Text("second".into())],
                },
                Message::user("third"),
            ],
        });

    app.update();

    let transcript = app
        .world_mut()
        .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
        .unwrap();
    assert_eq!(
        transcript.messages,
        vec![
            Message::user("first"),
            Message::Assistant {
                blocks: vec![AssistantBlock::Text("second".into())],
            },
            Message::user("third"),
        ]
    );
}

#[test]
fn operation_replaces_stale_snapshot_event_in_the_same_update() {
    let mut app = App::new();
    app.add_plugins(crate::history::HistoryPlugin);
    let session_id = SessionId("session-1".into());
    let session = app.world_mut().spawn((Session, session_id.clone())).id();
    app.world_mut()
        .resource_mut::<Messages<SnapshotReceived>>()
        .write(SnapshotReceived {
            session: session_id.clone(),
            messages: vec![Message::user("snapshot")],
        });
    app.update();
    app.world_mut()
        .resource_mut::<Messages<SnapshotReceived>>()
        .write(SnapshotReceived {
            session: session_id.clone(),
            messages: Vec::new(),
        });
    app.world_mut()
        .resource_mut::<Messages<OperationCommitted>>()
        .write(OperationCommitted(SerializedEvent {
            event_id: EventId::new("session:session-1:event:1"),
            session_id: session_id.clone(),
            actor_id: MemberId::local(&session_id),
            client_op_id: None,
            server_seq: 1,
            created_at_ms: 20,
            reply_to: None,
            message: Message::user("operation"),
        }));

    app.update();

    let transcript = app
        .world_mut()
        .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
        .unwrap();
    assert_eq!(transcript.messages, vec![Message::user("operation")]);
}

#[test]
fn operation_replacement_survives_a_later_snapshot() {
    let mut app = App::new();
    app.add_plugins(crate::history::HistoryPlugin);
    let session_id = SessionId("session-1".into());
    let session = app.world_mut().spawn((Session, session_id.clone())).id();
    app.world_mut()
        .resource_mut::<Messages<SnapshotReceived>>()
        .write(SnapshotReceived {
            session: session_id.clone(),
            messages: vec![Message::user("snapshot")],
        });
    app.update();
    app.world_mut()
        .resource_mut::<Messages<OperationCommitted>>()
        .write(OperationCommitted(SerializedEvent {
            event_id: EventId::new("session:session-1:event:1"),
            session_id: session_id.clone(),
            actor_id: MemberId::local(&session_id),
            client_op_id: None,
            server_seq: 1,
            created_at_ms: 20,
            reply_to: None,
            message: Message::user("operation"),
        }));
    app.update();
    app.world_mut()
        .resource_mut::<Messages<SnapshotReceived>>()
        .write(SnapshotReceived {
            session: session_id,
            messages: Vec::new(),
        });

    app.update();

    let transcript = app
        .world_mut()
        .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
        .unwrap();
    assert_eq!(transcript.messages, vec![Message::user("operation")]);
}

#[test]
fn repeated_snapshot_preserves_existing_timestamp() {
    let mut app = App::new();
    app.add_plugins(crate::history::HistoryPlugin);
    let session_id = SessionId("session-1".into());
    app.world_mut().spawn((Session, session_id.clone()));
    app.world_mut()
        .resource_mut::<Messages<SnapshotReceived>>()
        .write(SnapshotReceived {
            session: session_id.clone(),
            messages: vec![Message::user("hello")],
        });
    app.update();
    let event = app
        .world_mut()
        .query_filtered::<Entity, With<ConversationEvent>>()
        .single(app.world())
        .unwrap();
    app.world_mut().entity_mut(event).insert(CreatedAt(42));
    app.world_mut()
        .resource_mut::<Messages<SnapshotReceived>>()
        .write(SnapshotReceived {
            session: session_id,
            messages: vec![Message::user("hello")],
        });

    app.update();

    assert_eq!(
        app.world().get::<CreatedAt>(event).map(|value| value.0),
        Some(42)
    );
}
