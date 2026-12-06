use super::*;

#[test]
fn native_history_and_protocol_replay_keep_one_event_identity_in_both_orders() {
    let messages = vec![
        Message::user("history"),
        Message::Assistant {
            blocks: vec![AssistantBlock::Text("answer".into())],
        },
    ];
    for native_first in [true, false] {
        let mut fixture = Fixture::new(if native_first {
            Vec::new()
        } else {
            messages.clone()
        });
        let before = if native_first {
            Vec::new()
        } else {
            fixture
                .app
                .world_mut()
                .query_filtered::<(Entity, &EventIdentity), With<ConversationEvent>>()
                .iter(fixture.app.world())
                .map(|(entity, identity)| (entity, identity.event_id.clone()))
                .collect::<Vec<_>>()
        };
        let operation = fixture.operation(false);
        assert_eq!(
            fixture.receive(
                operation,
                vec![
                    (Some("native-user".into()), messages[0].clone()),
                    (Some("native-answer".into()), messages[1].clone())
                ],
                false,
                None
            ),
            Ok(true)
        );
        let before = if native_first {
            fixture
                .app
                .world_mut()
                .query_filtered::<(Entity, &EventIdentity), With<ConversationEvent>>()
                .iter(fixture.app.world())
                .map(|(entity, identity)| (entity, identity.event_id.clone()))
                .collect::<Vec<_>>()
        } else {
            before
        };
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
        for (entity, event_id) in before {
            assert_eq!(
                fixture
                    .app
                    .world()
                    .get::<EventIdentity>(entity)
                    .unwrap()
                    .event_id,
                event_id
            );
        }
    }
}

#[test]
fn grouped_protocol_replay_and_native_fragments_keep_the_first_event_shapes() {
    let user = Message::user("question");
    let first = Message::Assistant {
        blocks: vec![AssistantBlock::Text("first".into())],
    };
    let second = Message::Assistant {
        blocks: vec![AssistantBlock::Text("second".into())],
    };
    let grouped = Message::Assistant {
        blocks: vec![
            AssistantBlock::Text("first".into()),
            AssistantBlock::Text("second".into()),
        ],
    };
    for native_first in [false, true] {
        let expected = if native_first {
            vec![user.clone(), first.clone(), second.clone()]
        } else {
            vec![user.clone(), grouped.clone()]
        };
        let mut fixture = Fixture::new(if native_first {
            Vec::new()
        } else {
            expected.clone()
        });
        let operation = fixture.operation(false);
        assert_eq!(
            fixture.receive(
                operation,
                vec![
                    (Some("user".into()), user.clone()),
                    (Some("first".into()), first.clone()),
                    (Some("second".into()), second.clone())
                ],
                false,
                None
            ),
            Ok(true)
        );
        if native_first {
            fixture.app.world_mut().write_message(SnapshotReceived {
                session: SessionId::new("canonical"),
                messages: vec![user.clone(), grouped.clone()],
            });
            fixture.app.update();
        }
        assert_eq!(fixture.messages(), expected);
    }
}

#[test]
fn aliased_assistant_growth_shrink_and_reordering_preserve_the_event_identity() {
    let first = Message::Assistant {
        blocks: vec![AssistantBlock::Thinking("thought".into())],
    };
    let expanded = Message::Assistant {
        blocks: vec![
            AssistantBlock::Thinking("thought".into()),
            AssistantBlock::Text("answer".into()),
        ],
    };
    let reordered = Message::Assistant {
        blocks: vec![
            AssistantBlock::Text("answer".into()),
            AssistantBlock::Thinking("thought".into()),
        ],
    };
    for native in [false, true] {
        let mut fixture = Fixture::new(if native {
            Vec::new()
        } else {
            vec![first.clone()]
        });
        let event = if native {
            fixture.external("whole", first.clone())
        } else {
            fixture
                .app
                .world_mut()
                .query_filtered::<Entity, With<ConversationEvent>>()
                .single(fixture.app.world())
                .unwrap()
        };
        let identity = fixture
            .app
            .world()
            .get::<EventIdentity>(event)
            .unwrap()
            .clone();
        let created = *fixture.app.world().get::<CreatedAt>(event).unwrap();
        for message in [expanded.clone(), reordered.clone(), first.clone()] {
            if native {
                let operation = fixture.operation(false);
                assert_eq!(
                    fixture.receive(
                        operation,
                        vec![(Some("whole".into()), message.clone())],
                        false,
                        None
                    ),
                    Ok(true)
                );
            } else {
                fixture.app.world_mut().write_message(SnapshotReceived {
                    session: SessionId::new("canonical"),
                    messages: vec![message.clone()],
                });
                fixture.app.update();
            }
            assert_eq!(fixture.messages(), [message]);
            assert_eq!(
                fixture.app.world().get::<EventIdentity>(event),
                Some(&identity)
            );
            assert_eq!(
                fixture.app.world().get::<CreatedAt>(event).unwrap().0,
                created.0
            );
        }
    }
}

#[test]
fn replay_reactivates_a_removed_native_block_under_the_same_event() {
    let full = Message::Assistant {
        blocks: vec![
            AssistantBlock::Thinking("thought".into()),
            AssistantBlock::Text("answer".into()),
        ],
    };
    let shortened = Message::Assistant {
        blocks: vec![AssistantBlock::Thinking("thought".into())],
    };
    let mut fixture = Fixture::new(vec![full.clone()]);
    let event = fixture.external("whole", full.clone());
    let identity = fixture
        .app
        .world()
        .get::<EventIdentity>(event)
        .unwrap()
        .clone();
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(Some("whole".into()), shortened)],
            false,
            None
        ),
        Ok(true)
    );
    fixture.app.world_mut().write_message(SnapshotReceived {
        session: SessionId::new("canonical"),
        messages: vec![full.clone()],
    });
    fixture.app.update();
    assert_eq!(fixture.messages(), [full]);
    assert_eq!(
        fixture.app.world().get::<EventIdentity>(event),
        Some(&identity)
    );
}

#[test]
fn replay_growth_keeps_existing_native_fragments_and_adopts_the_new_part() {
    let first = Message::Assistant {
        blocks: vec![AssistantBlock::Thinking("thought".into())],
    };
    let second = Message::Assistant {
        blocks: vec![AssistantBlock::Text("answer".into())],
    };
    let third = Message::Assistant {
        blocks: vec![AssistantBlock::Text("later".into())],
    };
    let mut fixture = Fixture::new(Vec::new());
    let first_entity = fixture.external("first", first.clone());
    let second_entity = fixture.external("second", second.clone());
    for extra in [false, true] {
        let mut blocks = vec![
            AssistantBlock::Thinking("thought".into()),
            AssistantBlock::Text("answer".into()),
        ];
        if extra {
            blocks.push(AssistantBlock::Text("later".into()));
        }
        fixture.app.world_mut().write_message(SnapshotReceived {
            session: SessionId::new("canonical"),
            messages: vec![Message::Assistant { blocks }],
        });
        fixture.app.update();
    }
    assert_eq!(fixture.messages(), [first.clone(), second.clone(), third]);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<MessageContent>(first_entity)
            .unwrap()
            .0,
        first
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<MessageContent>(second_entity)
            .unwrap()
            .0,
        second
    );
}

#[test]
fn native_single_event_shrink_preserves_an_authoritative_operation() {
    let a = AssistantBlock::Text("a".into());
    let b = AssistantBlock::Text("b".into());
    let message = Message::Assistant {
        blocks: vec![a, b.clone()],
    };
    let mut fixture = Fixture::new(vec![message.clone()]);
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(Some("group".into()), message.clone())],
            false,
            None
        ),
        Ok(true)
    );
    let identity = fixture
        .app
        .world_mut()
        .query::<&EventIdentity>()
        .single(fixture.app.world())
        .unwrap()
        .clone();
    fixture
        .app
        .world_mut()
        .write_message(crate::OperationCommitted(
            vmux_api::session::ConversationEvent {
                event_id: identity.event_id,
                session_id: SessionId::new("canonical"),
                actor_id: identity.actor_id,
                client_op_id: identity.client_op_id,
                server_seq: identity.sequence,
                created_at_ms: 42,
                reply_to: identity.reply_to,
                message: message.clone(),
            },
        ));
    fixture.app.update();
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(Some("group".into()), Message::Assistant { blocks: vec![b] })],
            false,
            None
        ),
        Ok(true)
    );
    assert_eq!(fixture.messages(), [message]);
}

#[test]
fn native_group_partial_shrink_preserves_original_multi_block_event_identity() {
    for protected in [false, true] {
        let a = AssistantBlock::Text("a".into());
        let b = AssistantBlock::Text("b".into());
        let c = AssistantBlock::Text("c".into());
        let d = AssistantBlock::Text("d".into());
        let mut fixture = Fixture::new(vec![
            Message::Assistant {
                blocks: vec![a.clone(), b.clone()],
            },
            Message::Assistant {
                blocks: vec![c.clone(), d.clone()],
            },
        ]);
        let mut before: Vec<_> = fixture
            .app
            .world_mut()
            .query::<&EventIdentity>()
            .iter(fixture.app.world())
            .cloned()
            .collect();
        before.sort_by(|left, right| left.event_id.as_str().cmp(right.event_id.as_str()));
        let operation = fixture.operation(false);
        assert_eq!(
            fixture.receive(
                operation,
                vec![(
                    Some("group".into()),
                    Message::Assistant {
                        blocks: vec![a.clone(), b.clone(), c.clone(), d.clone()]
                    }
                )],
                false,
                None
            ),
            Ok(true)
        );
        if protected {
            let identity = fixture
                .app
                .world_mut()
                .query::<(&EventIdentity, &MessageContent)>()
                .iter(fixture.app.world())
                .find(|(_, content)| {
                    content.0
                        == Message::Assistant {
                            blocks: vec![c.clone(), d.clone()],
                        }
                })
                .unwrap()
                .0
                .clone();
            fixture
                .app
                .world_mut()
                .write_message(crate::OperationCommitted(
                    vmux_api::session::ConversationEvent {
                        event_id: identity.event_id,
                        session_id: SessionId::new("canonical"),
                        actor_id: identity.actor_id,
                        client_op_id: identity.client_op_id,
                        server_seq: identity.sequence,
                        created_at_ms: 42,
                        reply_to: identity.reply_to,
                        message: Message::Assistant {
                            blocks: vec![c.clone(), d.clone()],
                        },
                    },
                ));
            fixture.app.update();
        }
        for blocks in [
            vec![a.clone(), b.clone(), c.clone()],
            vec![a.clone(), b.clone(), c.clone(), d.clone()],
        ] {
            let operation = fixture.operation(false);
            let count = blocks.len();
            assert_eq!(
                fixture.receive(
                    operation,
                    vec![(Some("group".into()), Message::Assistant { blocks })],
                    false,
                    None
                ),
                Ok(true)
            );
            let tail = if count == 3 && !protected {
                vec![c.clone()]
            } else {
                vec![c.clone(), d.clone()]
            };
            assert_eq!(
                fixture.messages(),
                vec![
                    Message::Assistant {
                        blocks: vec![a.clone(), b.clone()]
                    },
                    Message::Assistant { blocks: tail }
                ]
            );
        }
        let mut after: Vec<_> = fixture
            .app
            .world_mut()
            .query::<&EventIdentity>()
            .iter(fixture.app.world())
            .cloned()
            .collect();
        after.sort_by(|left, right| left.event_id.as_str().cmp(right.event_id.as_str()));
        assert_eq!(after, before);
    }
}

#[test]
fn native_group_shrink_and_growth_reactivate_the_original_split_events() {
    let a = Message::Assistant {
        blocks: vec![AssistantBlock::Text("a".into())],
    };
    let b = Message::Assistant {
        blocks: vec![AssistantBlock::Text("b".into())],
    };
    let mut fixture = Fixture::new(vec![a.clone(), b.clone()]);
    let before: Vec<_> = fixture
        .app
        .world_mut()
        .query::<(Entity, &EventIdentity)>()
        .iter(fixture.app.world())
        .map(|(entity, id)| (entity, id.clone()))
        .collect();
    for blocks in [
        vec![
            AssistantBlock::Text("a".into()),
            AssistantBlock::Text("b".into()),
        ],
        vec![AssistantBlock::Text("a".into())],
        vec![
            AssistantBlock::Text("a".into()),
            AssistantBlock::Text("b".into()),
        ],
    ] {
        let operation = fixture.operation(false);
        assert_eq!(
            fixture.receive(
                operation,
                vec![(
                    Some("group".into()),
                    Message::Assistant {
                        blocks: blocks.clone()
                    }
                )],
                false,
                None
            ),
            Ok(true)
        );
        let expected = if blocks.len() == 1 {
            vec![a.clone()]
        } else {
            vec![a.clone(), b.clone()]
        };
        assert_eq!(fixture.messages(), expected);
    }
    for (entity, id) in before {
        assert_eq!(fixture.app.world().get::<EventIdentity>(entity), Some(&id));
    }
}

#[test]
fn native_group_shrink_preserves_an_authoritative_committed_operation() {
    let first = Message::Assistant {
        blocks: vec![AssistantBlock::Text("first".into())],
    };
    let second = Message::Assistant {
        blocks: vec![AssistantBlock::Text("second".into())],
    };
    let mut fixture = Fixture::new(vec![first.clone(), second.clone()]);
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(
                Some("group".into()),
                Message::Assistant {
                    blocks: vec![
                        AssistantBlock::Text("first".into()),
                        AssistantBlock::Text("second".into())
                    ]
                }
            )],
            false,
            None
        ),
        Ok(true)
    );
    let identity = fixture
        .app
        .world_mut()
        .query::<(&EventIdentity, &MessageContent)>()
        .iter(fixture.app.world())
        .find(|(_, content)| content.0 == second)
        .unwrap()
        .0
        .clone();
    fixture
        .app
        .world_mut()
        .write_message(crate::OperationCommitted(
            vmux_api::session::ConversationEvent {
                event_id: identity.event_id.clone(),
                session_id: SessionId::new("canonical"),
                actor_id: identity.actor_id.clone(),
                client_op_id: identity.client_op_id.clone(),
                server_seq: identity.sequence,
                created_at_ms: 42,
                reply_to: identity.reply_to.clone(),
                message: second.clone(),
            },
        ));
    fixture.app.update();
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(Some("group".into()), first.clone())],
            false,
            None
        ),
        Ok(true)
    );
    assert_eq!(fixture.messages(), [first, second]);
}

#[test]
fn duplicate_equal_blocks_keep_distinct_native_alias_targets_after_growth() {
    let mut fixture = Fixture::new(vec![Message::Assistant {
        blocks: vec![
            AssistantBlock::Text("same".into()),
            AssistantBlock::Text("same".into()),
        ],
    }]);
    let operation = fixture.operation(false);
    let unit = Message::Assistant {
        blocks: vec![AssistantBlock::Text("same".into())],
    };
    assert_eq!(
        fixture.receive(
            operation,
            vec![(Some("a".into()), unit.clone()), (Some("b".into()), unit)],
            false,
            None
        ),
        Ok(true)
    );
    fixture.app.world_mut().write_message(SnapshotReceived {
        session: SessionId::new("canonical"),
        messages: vec![Message::Assistant {
            blocks: vec![
                AssistantBlock::Text("same".into()),
                AssistantBlock::Text("same".into()),
                AssistantBlock::Text("new".into()),
            ],
        }],
    });
    fixture.app.update();
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(
                Some("b".into()),
                Message::Assistant {
                    blocks: vec![AssistantBlock::Text("changed".into())]
                }
            )],
            false,
            None
        ),
        Ok(true)
    );
    assert_eq!(
        fixture.messages(),
        [Message::Assistant {
            blocks: vec![
                AssistantBlock::Text("same".into()),
                AssistantBlock::Text("changed".into()),
                AssistantBlock::Text("new".into())
            ]
        }]
    );
}

#[test]
fn consecutive_snapshots_can_trim_then_restore_the_latest_content() {
    let user = Message::user("question");
    let first = Message::Assistant {
        blocks: vec![AssistantBlock::Text("before".into())],
    };
    let last = Message::Assistant {
        blocks: vec![AssistantBlock::Text("after".into())],
    };
    let mut fixture = Fixture::new(vec![user.clone(), first]);
    fixture.app.world_mut().write_message(SnapshotReceived {
        session: SessionId::new("canonical"),
        messages: vec![user.clone()],
    });
    fixture.app.world_mut().write_message(SnapshotReceived {
        session: SessionId::new("canonical"),
        messages: vec![user.clone(), last.clone()],
    });
    fixture.app.update();
    assert_eq!(fixture.messages(), [user, last]);
}

#[test]
fn source_replacement_replay_cannot_overwrite_an_old_native_event() {
    let mut fixture = Fixture::new(Vec::new());
    let old = fixture.external("record", Message::user("source A"));
    let identity = fixture
        .app
        .world()
        .get::<EventIdentity>(old)
        .unwrap()
        .clone();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.session)
        .insert(ProviderSessionId("source-B".into()));
    fixture.app.world_mut().write_message(SnapshotReceived {
        session: SessionId::new("canonical"),
        messages: vec![Message::user("source B")],
    });
    fixture.app.update();
    assert_eq!(
        fixture.app.world().get::<EventIdentity>(old),
        Some(&identity)
    );
    assert_eq!(
        fixture.app.world().get::<MessageContent>(old).unwrap().0,
        Message::user("source A")
    );
    assert_eq!(
        fixture.messages(),
        [Message::user("source A"), Message::user("source B")]
    );
}

#[test]
fn exhausted_sequence_refuses_the_whole_read_before_any_existing_entry_changes() {
    let mut fixture = Fixture::new(Vec::new());
    let event = fixture.external("native", Message::user("original"));
    let mut identity = fixture
        .app
        .world()
        .get::<EventIdentity>(event)
        .unwrap()
        .clone();
    identity.sequence = u64::MAX;
    fixture.app.world_mut().entity_mut(event).insert(identity);
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![
                (Some("native".into()), Message::user("changed")),
                (None, Message::user("new")),
            ],
            false,
            None
        ),
        Err("history sequence exhausted".into())
    );
    assert_eq!(fixture.messages(), [Message::user("original")]);
}

#[test]
fn removing_the_owner_cannot_materialize_events_from_a_late_completion() {
    let mut fixture = Fixture::new(Vec::new());
    let operation = fixture.operation(false);
    fixture.app.world_mut().despawn(fixture.session);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(None, Message::user("obsolete"))],
            true,
            None
        ),
        Ok(false)
    );
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<ConversationEvent>>()
            .iter(fixture.app.world())
            .count(),
        0
    );
}
