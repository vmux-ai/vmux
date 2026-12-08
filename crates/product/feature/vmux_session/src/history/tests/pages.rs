use super::*;

#[test]
fn partial_snapshot_prefix_keeps_its_place_between_new_native_pages() {
    let messages = (0..1230)
        .map(|index| Message::user(format!("Request {index}")))
        .collect::<Vec<_>>();
    let mut fixture = Fixture::new(messages[..300].to_vec());
    let facts = FileFacts {
        identity: "partial-file".into(),
        prefix: b"prefix".to_vec(),
        length: 1230,
        cursor: 1230,
        positions: (718..1230).map(|offset| (offset, 0)).collect(),
        before: Some(Boundary {
            byte: 718,
            message: 0,
        }),
    };
    let operation = fixture.operation(false);
    fixture
        .receive_file(
            operation,
            messages[718..]
                .iter()
                .cloned()
                .map(|message| (None, message))
                .collect(),
            true,
            None,
            Some(facts.clone()),
        )
        .unwrap();
    let original = fixture.transcript();
    let (operation, page) = fixture.page();
    assert_eq!(
        fixture.receive_file(
            operation,
            messages[206..718]
                .iter()
                .cloned()
                .map(|message| (None, message))
                .collect(),
            true,
            None,
            Some(FileFacts {
                positions: (206..718).map(|offset| (offset, 0)).collect(),
                before: Some(Boundary {
                    byte: 206,
                    message: 0
                }),
                ..facts.clone()
            })
        ),
        Ok(true)
    );
    crate::history::WindowMut(
        &mut fixture
            .app
            .world_mut()
            .get_mut::<Window>(fixture.session)
            .unwrap(),
    )
    .finish(page);
    let expanded = fixture.transcript();
    assert_eq!(expanded.messages.len(), 1230);
    assert_eq!(expanded.messages, messages);
    assert_eq!(&expanded.event_ids[..300], &original.event_ids[..300]);
    let before = fixture
        .app
        .world_mut()
        .query_filtered::<(Entity, &Order), With<ConversationEvent>>()
        .iter(fixture.app.world())
        .map(|(entity, order)| (entity, order.0))
        .collect::<Vec<_>>();
    let (operation, page) = fixture.page();
    fixture
        .receive_file(
            operation,
            messages[..206]
                .iter()
                .cloned()
                .map(|message| (None, message))
                .collect(),
            true,
            None,
            Some(FileFacts {
                positions: (0..206).map(|offset| (offset, 0)).collect(),
                before: None,
                ..facts
            }),
        )
        .unwrap();
    crate::history::WindowMut(
        &mut fixture
            .app
            .world_mut()
            .get_mut::<Window>(fixture.session)
            .unwrap(),
    )
    .finish(page);
    assert_eq!(fixture.transcript(), expanded);
    for (entity, order) in before {
        assert_eq!(fixture.app.world().get::<Order>(entity).unwrap().0, order);
    }
}

#[test]
fn a_native_page_can_fill_a_hole_inside_a_cached_assistant_event() {
    let a = AssistantBlock::Text("A".into());
    let b = AssistantBlock::Text("B".into());
    let c = AssistantBlock::Text("C".into());
    let mut fixture = Fixture::new(vec![
        Message::user("Request"),
        Message::Assistant {
            blocks: vec![a.clone(), c.clone()],
        },
    ]);
    let original = fixture.transcript();
    let file = FileFacts {
        identity: "grouped-file".into(),
        prefix: b"prefix".to_vec(),
        length: 100,
        cursor: 100,
        positions: vec![(20, 0)],
        before: Some(Boundary {
            byte: 20,
            message: 0,
        }),
    };
    let operation = fixture.operation(false);
    fixture
        .receive_file(
            operation,
            vec![(
                None,
                Message::Assistant {
                    blocks: vec![c.clone()],
                },
            )],
            true,
            None,
            Some(file.clone()),
        )
        .unwrap();
    let (operation, page) = fixture.page();
    let result = fixture.receive_file(
        operation,
        vec![
            (
                None,
                Message::Assistant {
                    blocks: vec![a.clone()],
                },
            ),
            (
                None,
                Message::Assistant {
                    blocks: vec![b.clone()],
                },
            ),
        ],
        true,
        None,
        Some(FileFacts {
            positions: vec![(10, 0), (15, 0)],
            before: None,
            ..file
        }),
    );
    assert_eq!(result, Ok(true));
    crate::history::WindowMut(
        &mut fixture
            .app
            .world_mut()
            .get_mut::<Window>(fixture.session)
            .unwrap(),
    )
    .finish(page);
    let full = fixture.transcript();
    assert_eq!(
        full.messages,
        vec![
            Message::user("Request"),
            Message::Assistant {
                blocks: vec![a, b, c]
            }
        ]
    );
    assert_eq!(full.event_ids, original.event_ids);
    fixture.app.world_mut().write_message(SnapshotReceived {
        session: SessionId::new("canonical"),
        messages: full.messages.clone(),
    });
    fixture.app.update();
    assert_eq!(fixture.transcript(), full);
}

#[test]
fn cached_snapshot_prefix_is_reused_when_loading_native_older_pages() {
    let messages = (0..1230)
        .map(|index| Message::user(format!("Request {index}")))
        .collect::<Vec<_>>();
    let mut fixture = Fixture::new(messages.clone());
    let original = fixture.transcript();
    let facts = FileFacts {
        identity: "cached-file".into(),
        prefix: b"prefix".to_vec(),
        length: 1230,
        cursor: 1230,
        positions: (718..1230).map(|offset| (offset, 0)).collect(),
        before: Some(Boundary {
            byte: 718,
            message: 0,
        }),
    };
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive_file(
            operation,
            messages[718..]
                .iter()
                .cloned()
                .map(|message| (None, message))
                .collect(),
            true,
            None,
            Some(facts.clone())
        ),
        Ok(true)
    );
    let (operation, page) = fixture.page();
    assert_eq!(
        fixture.receive_file(
            operation,
            messages[206..718]
                .iter()
                .cloned()
                .map(|message| (None, message))
                .collect(),
            true,
            None,
            Some(FileFacts {
                positions: (206..718).map(|offset| (offset, 0)).collect(),
                before: Some(Boundary {
                    byte: 206,
                    message: 0
                }),
                ..facts
            })
        ),
        Ok(true)
    );
    crate::history::WindowMut(
        &mut fixture
            .app
            .world_mut()
            .get_mut::<Window>(fixture.session)
            .unwrap(),
    )
    .finish(page);
    assert_eq!(fixture.transcript(), original);
}

#[test]
fn older_native_pages_preserve_ids_repeated_prompts_and_live_replies() {
    let mut fixture = Fixture::new(Vec::new());
    let file = FileFacts {
        identity: "stable-file".into(),
        prefix: b"stable-prefix".to_vec(),
        length: 100,
        cursor: 100,
        positions: vec![(40, 0), (50, 0)],
        before: Some(Boundary {
            byte: 40,
            message: 0,
        }),
    };
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive_file(
            operation,
            vec![
                (None, Message::user("Current request")),
                (
                    None,
                    Message::Assistant {
                        blocks: vec![AssistantBlock::Text("Current answer".into())]
                    }
                ),
            ],
            true,
            None,
            Some(file.clone())
        ),
        Ok(true)
    );
    fixture
        .app
        .world_mut()
        .write_message(ConversationAppendReceived {
            session: SessionId::new("canonical"),
            messages: vec![Message::user("Repeated request")],
        });
    fixture.app.update();
    let original = fixture.transcript();
    let (operation, page) = fixture.page();
    assert_eq!(
        fixture.receive_file(
            operation,
            vec![
                (None, Message::user("Repeated request")),
                (
                    None,
                    Message::Assistant {
                        blocks: vec![AssistantBlock::Text("Older answer".into())]
                    }
                ),
            ],
            true,
            None,
            Some(FileFacts {
                positions: vec![(10, 0), (20, 0)],
                before: None,
                ..file.clone()
            })
        ),
        Ok(true)
    );
    crate::history::WindowMut(
        &mut fixture
            .app
            .world_mut()
            .get_mut::<Window>(fixture.session)
            .unwrap(),
    )
    .finish(page);
    let loaded = fixture.transcript();
    assert_eq!(
        loaded.messages,
        vec![
            Message::user("Repeated request"),
            Message::Assistant {
                blocks: vec![AssistantBlock::Text("Older answer".into())]
            },
            Message::user("Current request"),
            Message::Assistant {
                blocks: vec![AssistantBlock::Text("Current answer".into())]
            },
            Message::user("Repeated request"),
        ]
    );
    assert_eq!(&loaded.event_ids[2..], original.event_ids.as_slice());
    assert!(
        !fixture
            .app
            .world()
            .get::<Window>(fixture.session)
            .unwrap()
            .has_older
    );
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive_file(
            operation,
            vec![
                (None, Message::user("Repeated request")),
                (
                    None,
                    Message::Assistant {
                        blocks: vec![AssistantBlock::Text("Older answer".into())]
                    }
                ),
                (None, Message::user("Current request")),
                (
                    None,
                    Message::Assistant {
                        blocks: vec![AssistantBlock::Text("Current answer".into())]
                    }
                ),
            ],
            true,
            None,
            Some(FileFacts {
                positions: vec![(10, 0), (20, 0), (40, 0), (50, 0)],
                before: None,
                ..file
            })
        ),
        Ok(true)
    );
    assert_eq!(fixture.transcript(), loaded);
    fixture
        .app
        .world_mut()
        .write_message(ConversationAppendReceived {
            session: SessionId::new("canonical"),
            messages: vec![Message::Assistant {
                blocks: vec![AssistantBlock::Text("Live answer".into())],
            }],
        });
    fixture.app.update();
    let transcript = fixture.transcript();
    let identity = fixture
        .app
        .world_mut()
        .query::<&EventIdentity>()
        .iter(fixture.app.world())
        .find(|identity| Some(&identity.event_id) == transcript.event_ids.last())
        .unwrap();
    assert_eq!(identity.reply_to.as_ref(), original.event_ids.last());
    let expected = transcript.messages;
    fixture.roundtrip();
    assert_eq!(fixture.messages(), expected);
}

#[test]
fn stale_or_malformed_file_reads_cannot_advance_the_accepted_generation() {
    let mut fixture = Fixture::new(Vec::new());
    let facts = FileFacts {
        before: None,
        identity: "original".into(),
        prefix: b"prefix".to_vec(),
        length: 100,
        cursor: 20,
        positions: vec![(10, 0)],
    };
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive_file(
            operation,
            vec![(None, Message::user("kept"))],
            true,
            None,
            Some(facts.clone())
        ),
        Ok(true)
    );
    let stale = fixture.operation(false);
    let current = fixture.operation(false);
    let replacement = FileFacts {
        before: None,
        identity: "replacement".into(),
        ..facts.clone()
    };
    assert_eq!(
        fixture.receive_file(
            stale,
            vec![(None, Message::user("stale"))],
            true,
            None,
            Some(replacement.clone())
        ),
        Ok(false)
    );
    assert_eq!(
        fixture.receive_file(
            current,
            vec![(None, Message::user("kept"))],
            true,
            None,
            Some(facts.clone())
        ),
        Ok(true)
    );
    assert_eq!(fixture.messages(), [Message::user("kept")]);
    for positions in [Vec::new(), vec![(20, 0)], vec![(10, 0), (10, 0)]] {
        let operation = fixture.operation(false);
        let entries = if positions.len() == 2 {
            vec![(None, Message::user("bad")); 2]
        } else {
            vec![(None, Message::user("bad"))]
        };
        assert_eq!(
            fixture.receive_file(
                operation,
                entries,
                true,
                None,
                Some(FileFacts {
                    before: None,
                    positions,
                    ..replacement.clone()
                })
            ),
            Err("invalid native file positions".into())
        );
    }
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive_file(
            operation,
            vec![(None, Message::user("kept"))],
            true,
            None,
            Some(facts)
        ),
        Ok(true)
    );
    assert_eq!(fixture.messages(), [Message::user("kept")]);
}

#[test]
fn stored_aliases_restore_retired_events_and_preserve_operations_and_file_retry() {
    let a = AssistantBlock::Text("a".into());
    let b = AssistantBlock::Text("b".into());
    let c = AssistantBlock::Text("c".into());
    let mut fixture = Fixture::new(vec![
        Message::Assistant {
            blocks: vec![a.clone()],
        },
        Message::Assistant {
            blocks: vec![b.clone()],
        },
        Message::Assistant {
            blocks: vec![c.clone()],
        },
    ]);
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(
                Some("group".into()),
                Message::Assistant {
                    blocks: vec![a.clone(), b.clone(), c.clone()]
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
        .find(|(_, content)| {
            content.0
                == Message::Assistant {
                    blocks: vec![c.clone()],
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
                event_id: identity.event_id.clone(),
                session_id: SessionId::new("canonical"),
                actor_id: identity.actor_id.clone(),
                client_op_id: identity.client_op_id.clone(),
                server_seq: identity.sequence,
                created_at_ms: 42,
                reply_to: identity.reply_to.clone(),
                message: Message::Assistant {
                    blocks: vec![c.clone()],
                },
            },
        ));
    fixture.app.update();
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(
                Some("group".into()),
                Message::Assistant {
                    blocks: vec![a.clone()]
                }
            )],
            false,
            None
        ),
        Ok(true)
    );
    let facts = FileFacts {
        before: None,
        identity: "stable".into(),
        prefix: b"prefix".to_vec(),
        length: 100,
        cursor: 20,
        positions: vec![(10, 0)],
    };
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive_file(
            operation,
            vec![(None, Message::user("file entry"))],
            true,
            None,
            Some(facts.clone())
        ),
        Ok(true)
    );
    let expected = vec![
        Message::Assistant {
            blocks: vec![a.clone()],
        },
        Message::Assistant {
            blocks: vec![c.clone()],
        },
        Message::user("file entry"),
    ];
    assert_eq!(fixture.messages(), expected);
    fixture.roundtrip();
    assert_eq!(fixture.messages(), expected);
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive_file(
            operation,
            vec![(None, Message::user("file entry"))],
            true,
            None,
            Some(facts)
        ),
        Ok(true)
    );
    assert_eq!(fixture.messages(), expected);
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(
                Some("group".into()),
                Message::Assistant {
                    blocks: vec![a.clone(), b.clone(), c.clone()]
                }
            )],
            true,
            None
        ),
        Ok(true)
    );
    assert_eq!(
        fixture.messages(),
        vec![
            Message::Assistant {
                blocks: vec![a.clone()]
            },
            Message::Assistant { blocks: vec![b] },
            Message::Assistant {
                blocks: vec![c.clone()]
            },
            Message::user("file entry")
        ]
    );
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive(
            operation,
            vec![(Some("group".into()), Message::Assistant { blocks: vec![a] })],
            true,
            None
        ),
        Ok(true)
    );
    assert_eq!(fixture.messages(), expected);
}

#[test]
fn file_position_retry_reuses_events_outside_the_tail_and_keeps_new_repeated_text() {
    let mut fixture = Fixture::new(Vec::new());
    let mut entries = Vec::new();
    let mut positions = Vec::new();
    for number in 0..600 {
        entries.push((None, Message::user(format!("message {number}"))));
        positions.push((number * 10, 0));
    }
    let facts = FileFacts {
        before: None,
        identity: "inode:1".into(),
        prefix: b"prefix".to_vec(),
        length: 10000,
        cursor: 6000,
        positions,
    };
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive_file(operation, entries.clone(), false, None, Some(facts.clone())),
        Ok(true)
    );
    let expected = fixture.messages();
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive_file(operation, entries, false, None, Some(facts)),
        Ok(true)
    );
    assert_eq!(fixture.messages(), expected);
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive_file(
            operation,
            vec![(None, Message::user("message 0"))],
            true,
            None,
            Some(FileFacts {
                before: None,
                identity: "inode:1".into(),
                prefix: b"prefix appended".to_vec(),
                length: 11000,
                cursor: 10010,
                positions: vec![(10000, 0)],
            })
        ),
        Ok(true)
    );
    let mut expected = expected;
    expected.push(Message::user("message 0"));
    assert_eq!(fixture.messages(), expected);
    let operation = fixture.operation(false);
    assert_eq!(
        fixture.receive_file(
            operation,
            vec![(None, Message::user("message 0"))],
            false,
            None,
            Some(FileFacts {
                before: None,
                identity: "inode:1".into(),
                prefix: b"prefix appended".to_vec(),
                length: 11000,
                cursor: 10,
                positions: vec![(0, 0)],
            })
        ),
        Ok(true)
    );
    assert_eq!(fixture.messages(), expected);
}
