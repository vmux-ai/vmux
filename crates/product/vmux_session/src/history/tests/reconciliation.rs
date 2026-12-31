use super::*;
use vmux_api::protocol::AgentPromptComposition;
use vmux_api::session::ToolKind;

#[test]
fn file_generations_and_decoder_subrecords_have_separate_aliases() {
    let mut fixture = Fixture::new(Vec::new());
    for (identity, prefix, length) in [
        ("first", "prefix", 100),
        ("second", "prefix", 100),
        ("second", "prefix", 20),
        ("second", "edited", 20),
    ] {
        let operation = fixture.operation(false);
        let facts = FileFacts {
            before: None,
            identity: identity.into(),
            prefix: prefix.as_bytes().to_vec(),
            length,
            cursor: 20,
            positions: vec![(10, 0), (10, 1)],
        };
        let entries = vec![(None, Message::from("same")), (None, Message::from("same"))];
        assert_eq!(
            fixture.receive_file(operation, entries.clone(), true, None, Some(facts.clone())),
            Ok(true)
        );
        let count = fixture.messages().len();
        let operation = fixture.operation(false);
        assert_eq!(
            fixture.receive_file(operation, entries, true, None, Some(facts)),
            Ok(true)
        );
        assert_eq!(fixture.messages().len(), count);
    }
    assert_eq!(fixture.messages(), vec![Message::from("same"); 8]);
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(Some("file".into()), Message::from("external"))],
            true,
            None
        ),
        Ok(true)
    );
    assert_eq!(fixture.messages().len(), 9);
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(Some("file".into()), Message::from("changed"))],
            true,
            None
        ),
        Ok(true)
    );
    let mut expected = vec![Message::from("same"); 8];
    expected.push(Message::from("changed"));
    assert_eq!(fixture.messages(), expected);
}

#[test]
fn mutable_provider_entries_update_the_canonical_event_without_changing_identity() {
    let mut fixture = Fixture::new(Vec::new());
    let event = fixture.external("native", Message::from("first"));
    let identity = fixture
        .app
        .world()
        .get::<EventIdentity>(event)
        .unwrap()
        .clone();
    assert_eq!(fixture.external("native", Message::from("updated")), event);
    assert_eq!(
        fixture.app.world().get::<EventIdentity>(event).unwrap(),
        &identity
    );
    assert_eq!(fixture.messages(), [Message::from("updated")]);
    let changed = fixture
        .app
        .world()
        .entity(event)
        .get_ref::<MessageContent>()
        .unwrap()
        .last_changed();
    assert_eq!(fixture.external("native", Message::from("updated")), event);
    assert_eq!(
        fixture
            .app
            .world()
            .entity(event)
            .get_ref::<MessageContent>()
            .unwrap()
            .last_changed(),
        changed
    );
}

#[test]
fn accepted_source_identity_survives_adoption_until_metadata_commit() {
    let mut fixture = Fixture::new(Vec::new());
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(Some("native".into()), Message::from("accepted"))],
            false,
            None
        ),
        Ok(true)
    );
    assert!(fixture.app.world().get::<Read>(operation).is_some());
    assert!(fixture.app.world().get::<Applied>(operation).is_some());
    fixture.app.world_mut().write_message(Received {
        operation,
        entries: vec![(Some("native".into()), Message::from("duplicate"))],
        tail: false,
        error: None,
        updated_at: 42,
        file: None,
    });
    fixture.app.update();
    assert_eq!(fixture.messages(), [Message::from("accepted")]);
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<Committed>>()
            .is_empty()
    );
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.session)
        .insert(ProviderSessionId("replacement".into()));
    let session = fixture.session;
    let matched = fixture
        .app
        .world_mut()
        .run_system_once(move |versions: Versions, reads: Query<&Read>| {
            versions.matches(session, reads.get(operation).unwrap())
        })
        .unwrap();
    assert!(!matched);
}

#[test]
fn provider_tail_reconciles_grouping_prompt_metadata_and_equivalent_tool_arguments() {
    let prompt = String::from(AgentPromptComposition("first", Some("private context")));
    let tool = AssistantBlock::ToolUse {
        call_id: "call".into(),
        name: "Bash".into(),
        args: "{\"a\":1,\"b\":2}".into(),
        kind: Some(ToolKind::Execute),
        parent_call_id: None,
    };
    let mut fixture = Fixture::new(vec![
        Message::from(prompt),
        Message::Assistant {
            blocks: vec![AssistantBlock::Text("context".into()), tool],
        },
    ]);
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![
                (None, Message::from("first")),
                (
                    None,
                    Message::Assistant {
                        blocks: vec![AssistantBlock::Text("context".into())]
                    }
                ),
                (
                    None,
                    Message::Assistant {
                        blocks: vec![AssistantBlock::ToolUse {
                            call_id: "call".into(),
                            name: "Execute command".into(),
                            args: "{ \"b\":2, \"a\":1 }".into(),
                            kind: None,
                            parent_call_id: None
                        }]
                    }
                ),
                (None, Message::from("new")),
            ],
            true,
            None
        ),
        Ok(true)
    );
    let messages = fixture.messages();
    assert_eq!(messages.len(), 3);
    assert_eq!(messages[2], Message::from("new"));
}

#[test]
fn local_input_or_mutable_event_changes_reject_a_late_provider_read() {
    for mutable in [false, true] {
        let mut fixture = Fixture::new(vec![Message::from("cached")]);
        let operation = fixture.operation(false);
        if mutable {
            let event = fixture
                .app
                .world_mut()
                .query_filtered::<Entity, With<ConversationEvent>>()
                .single(fixture.app.world())
                .unwrap();
            fixture
                .app
                .world_mut()
                .entity_mut(event)
                .insert(MessageContent(Message::from("changed")));
        } else {
            fixture
                .app
                .world_mut()
                .write_message(ConversationAppendReceived {
                    session: SessionId::new("canonical"),
                    messages: vec![Message::from("local")],
                });
        }
        assert_eq!(
            fixture.receive(
                operation,
                vec![(None, Message::from("obsolete"))],
                true,
                None
            ),
            Ok(false)
        );
        assert!(!fixture.messages().contains(&Message::from("obsolete")));
    }
}

#[test]
fn source_replacement_operation_replacement_and_successful_retry_refuse_old_history() {
    for change in 0..3 {
        let mut fixture = Fixture::new(vec![Message::from("cached")]);
        let operation = fixture.operation(true);
        match change {
            0 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.session)
                    .insert(ProviderSessionId("replacement".into()));
            }
            1 => {
                fixture.operation(false);
            }
            _ => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.session)
                    .insert(RunState::Idle);
            }
        }
        assert_eq!(
            fixture.receive(
                operation,
                vec![(None, Message::from("obsolete"))],
                true,
                None
            ),
            Ok(false)
        );
        assert_eq!(fixture.messages(), [Message::from("cached")]);
    }
}

#[test]
fn empty_and_failed_provider_results_preserve_cached_history() {
    for error in [None::<String>, Some("provider unavailable".into())] {
        let mut fixture = Fixture::new(vec![Message::from("cached")]);
        let operation = fixture.operation(false);
        let expected = if let Some(error) = &error {
            Err(error.clone())
        } else {
            Ok(true)
        };
        assert_eq!(
            fixture.receive(operation, Vec::new(), true, error),
            expected
        );
        assert_eq!(fixture.messages(), [Message::from("cached")]);
    }
}

#[test]
fn replay_replaces_only_compatible_snapshot_events_without_duplicating_provider_history() {
    let mut fixture = Fixture::new(Vec::new());
    let operation = fixture.operation(false);
    let messages = vec![
        Message::from("history"),
        Message::Assistant {
            blocks: vec![AssistantBlock::Text("answer".into())],
        },
    ];
    assert_eq!(
        fixture.receive(
            operation,
            messages
                .iter()
                .cloned()
                .map(|message| (None, message))
                .collect(),
            true,
            None
        ),
        Ok(true)
    );
    assert_eq!(fixture.messages(), messages);
    fixture.app.world_mut().write_message(SnapshotReceived {
        session: SessionId::new("canonical"),
        messages: messages.clone(),
    });
    fixture.app.update();
    assert_eq!(fixture.messages(), messages);
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<ConversationEvent>>()
            .iter(fixture.app.world())
            .count(),
        2
    );
}
