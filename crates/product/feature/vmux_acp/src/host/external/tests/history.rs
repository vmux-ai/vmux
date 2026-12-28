use super::*;

#[test]
fn matching_conversations_requires_the_same_family_even_with_equal_provider_ids() {
    let mut app = App::new();
    app.add_message::<ProviderConversationChanged>()
        .add_systems(Update, super::super::request_changed_conversations);
    let codex = app
        .world_mut()
        .spawn((
            Session,
            ProviderKind("acp:codex-acp".into()),
            ProviderSessionId("same".into()),
            vmux_ecs::LastActivatedAt(0),
        ))
        .id();
    let claude = app
        .world_mut()
        .spawn((
            Session,
            ProviderKind("acp:claude".into()),
            ProviderSessionId("same".into()),
            vmux_ecs::LastActivatedAt(0),
        ))
        .id();
    let vibe = app
        .world_mut()
        .spawn((
            Session,
            ProviderKind("acp:mistral-vibe".into()),
            ProviderSessionId("same".into()),
            vmux_ecs::LastActivatedAt(0),
        ))
        .id();
    app.world_mut().write_message(ProviderConversationChanged {
        session: ProviderSessionKey::new(
            ProviderKind("acp:codex".into()),
            ProviderSessionId("same".into()),
        ),
        updated_at: 1,
    });
    app.update();

    assert!(
        app.world()
            .get::<ConversationRefreshRequested>(codex)
            .is_some()
    );
    assert!(
        app.world()
            .get::<ConversationRefreshRequested>(claude)
            .is_none()
    );
    assert!(
        app.world()
            .get::<ConversationRefreshRequested>(vibe)
            .is_none()
    );
}

#[test]
fn shared_jsonl_reader_follows_a_wrapped_chat_log_with_a_cached_path() {
    let directory = tempfile::tempdir().unwrap();
    let root = directory.path().join("projects/work");
    std::fs::create_dir_all(&root).unwrap();
    let path = root.join("thread.jsonl");
    std::fs::write(
        &path,
        "{\"type\":\"user\",\"message\":{\"role\":\"user\",\"content\":\"first\"}}\n",
    )
    .unwrap();
    let paths = SourcePaths {
        codex: directory.path().into(),
        claude: directory.path().into(),
        vibe: directory.path().into(),
    };
    let first = ConversationSource::new(
        &ProviderKind("acp:claude".into()),
        &ProviderSessionId("thread".into()),
        0,
    )
    .unwrap()
    .read(&paths, None, NativeReaders::default(), None, None)
    .unwrap();
    assert_eq!(
        first.messages(),
        [vmux_api::session::Message::user("first")]
    );
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    file.write_all(b"{\"type\":\"assistant\",\"message\":{\"role\":\"assistant\",\"content\":[{\"type\":\"text\",\"text\":\"next\"}]}}\n").unwrap();
    let next = ConversationSource::new(
        &ProviderKind("acp:claude".into()),
        &ProviderSessionId("thread".into()),
        0,
    )
    .unwrap()
    .read(
        &paths,
        Some(first.cursor),
        NativeReaders::default(),
        first.path,
        first.history.file,
    )
    .unwrap();
    assert_eq!(
        next.messages(),
        [vmux_api::session::Message::Assistant {
            blocks: vec![vmux_api::session::AssistantBlock::Text("next".into())]
        }]
    );
}

#[test]
fn conversation_watch_reads_appends_before_the_writer_closes_and_releases_unused_files() {
    let mut fixture = FailedReadFixture::new();
    fixture.finish();
    let path = fixture
        .app
        .world()
        .get::<ConversationFile>(fixture.session)
        .unwrap()
        .0
        .clone();
    let cursor = fixture
        .app
        .world()
        .get::<ConversationCursor>(fixture.session)
        .unwrap()
        .0;
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    let (sender, receiver) = vmux_ecs::channel::ChannelSender::unbounded();
    let mut watch = ConversationWatch::start(sender);
    let key = ProviderSessionKey::new(
        ProviderKind("acp:codex".into()),
        ProviderSessionId("01a14fcc-f46a-7c12-b000-779be98d72ae".into()),
    );
    watch.set_paths(
        [ConversationTarget {
            session: key.clone(),
            path: path.clone(),
        }]
        .into_iter()
        .collect(),
    );
    let initial_deadline = Instant::now() + Duration::from_secs(2);
    while receiver.try_recv().is_none() {
        assert!(Instant::now() < initial_deadline);
        std::thread::sleep(Duration::from_millis(10));
    }
    file.write_all(b"{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"live update\"}]}}\n").unwrap();
    file.flush().unwrap();
    let update_deadline = Instant::now() + Duration::from_secs(2);
    let changed = loop {
        if let Some(change) = receiver.try_recv() {
            break change;
        }
        assert!(Instant::now() < update_deadline);
        std::thread::sleep(Duration::from_millis(10));
    };
    assert!(matches!(
        changed,
        SourceChange::ConversationActivity(ref changed_key, _) if changed_key == &key
    ));
    let read = codex::Reader::at(fixture._directory.path())
        .conversation(
            "01a14fcc-f46a-7c12-b000-779be98d72ae",
            Timestamp("2026-10-18T16:16:34.454Z").parse(),
            Some(cursor),
            None,
        )
        .unwrap();
    assert_eq!(
        read.messages(),
        [vmux_api::session::Message::user("live update")]
    );
    watch.set_paths(HashSet::new());
    std::thread::sleep(ConversationWatch::POLL_INTERVAL * 2);
    while receiver.try_recv().is_some() {}
    file.write_all(b"after detach\n").unwrap();
    file.flush().unwrap();
    std::thread::sleep(ConversationWatch::POLL_INTERVAL * 3);
    assert!(receiver.try_recv().is_none());
}

struct PagingFixture {
    app: App,
    session: Entity,
    view: Entity,
    file: PathBuf,
    directory: tempfile::TempDir,
}

impl PagingFixture {
    fn new(count: usize) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let file = directory.path().join("history.jsonl");
        let mut body = String::new();
        for index in 0..count {
            let role = if index == 0 { "user" } else { "assistant" };
            let text = if index == 0 {
                "First request".to_string()
            } else {
                format!("Answer {index}")
            };
            body.push_str(&serde_json::json!({"role": role, "content": text}).to_string());
            body.push('\n');
        }
        std::fs::write(&file, body).unwrap();
        let mut app = App::new();
        app.add_plugins((
            (
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                vmux_ecs::time::TimePlugin,
                vmux_ecs::OperationPlugin,
                vmux_job::JobsPlugin,
            ),
            vmux_session::history::HistoryPlugin,
            HistoryReadPlugin,
        ));
        app.world_mut().spawn(SourcePaths {
            codex: directory.path().join("codex"),
            claude: directory.path().to_path_buf(),
            vibe: directory.path().join("vibe"),
        });
        let id = SessionId::new("paged");
        let session = app
            .world_mut()
            .spawn((
                Session,
                id.clone(),
                ProviderKind("acp:claude".into()),
                ProviderSessionId("history".into()),
                CreatedAt(0),
                RunState::Idle,
                ConversationFile(file.clone()),
                ConversationSourceScope(ProviderSessionKey::new(
                    ProviderKind("acp:claude".into()),
                    ProviderSessionId("history".into()),
                )),
            ))
            .id();
        let stack = app
            .world_mut()
            .spawn(EntityTarget::<Session>::new(session))
            .id();
        let view = app
            .world_mut()
            .spawn((
                SessionView,
                PageReady,
                ChildOf(stack),
                PageMetadata {
                    url: Route::Session(id).url("vmux"),
                    ..Default::default()
                },
            ))
            .id();
        app.update();
        let read = app
            .world_mut()
            .run_system_once(move |versions: HistoryVersions| versions.capture(session, false))
            .unwrap()
            .unwrap();
        let operation = app.world_mut().spawn((ChildOf(session), read)).id();
        app.world_mut()
            .entity_mut(session)
            .insert(EntityTarget::<HistoryRead>::new(operation));
        let mut tail = conversation::FileConversation::new(&file)
            .read(
                None,
                None,
                conversation::FileConversation::TAIL_BYTES,
                |line| Vec::from(conversation::ChatLine(line)),
            )
            .unwrap()
            .history;
        tail.operation = operation;
        app.world_mut().write_message(tail);
        app.update();
        Self {
            app,
            session,
            view,
            file,
            directory,
        }
    }

    fn request(&mut self) {
        let generation = self
            .app
            .world()
            .get::<vmux_contract::session::history::Window>(self.session)
            .unwrap()
            .generation;
        self.app
            .world_mut()
            .write_message(vmux_contract::session::history::MoreRequest {
                session: SessionId::new("paged"),
                generation,
            });
        self.app.update();
    }

    fn finish(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(3);
        loop {
            self.app.update();
            if !self
                .app
                .world()
                .get::<vmux_contract::session::history::Window>(self.session)
                .unwrap()
                .loading
            {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "older-history operation did not finish"
            );
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn transcript(&mut self) -> vmux_contract::session::Transcript {
        let session = self.session;
        self.app
            .world_mut()
            .run_system_once(move |transcripts: Transcripts| transcripts.get(session))
            .unwrap()
    }
}

#[test]
fn nonfocused_history_retries_a_failed_page_and_reaches_the_first_prompt() {
    let mut fixture = PagingFixture::new(1230);
    let tail = fixture.transcript();
    assert_eq!(tail.messages.len(), 512);
    let missing = fixture
        .directory
        .path()
        .join("temporarily-unavailable.jsonl");
    std::fs::rename(&fixture.file, &missing).unwrap();
    fixture.request();
    fixture.finish();
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_contract::session::history::Window>(fixture.session)
            .unwrap()
            .has_older
    );
    assert_eq!(fixture.transcript(), tail);
    std::fs::rename(&missing, &fixture.file).unwrap();
    while fixture
        .app
        .world()
        .get::<vmux_contract::session::history::Window>(fixture.session)
        .unwrap()
        .has_older
    {
        fixture.request();
        fixture.finish();
    }
    let full = fixture.transcript();
    assert_eq!(full.messages.len(), 1230);
    assert_eq!(
        full.messages[0],
        vmux_api::session::Message::user("First request")
    );
    for (index, message) in full.messages.iter().enumerate().skip(1) {
        assert_eq!(
            *message,
            vmux_api::session::Message::Assistant {
                blocks: vec![vmux_api::session::AssistantBlock::Text(format!(
                    "Answer {index}"
                ))],
            }
        );
    }
    assert_eq!(&full.event_ids[718..], tail.event_ids.as_slice());
    assert_eq!(
        full.event_ids.iter().collect::<HashSet<_>>().len(),
        full.event_ids.len()
    );
    assert!(
        !fixture
            .app
            .world()
            .entity(fixture.view)
            .contains::<vmux_ecs::KeyboardOwner>()
    );
}

#[test]
fn closing_the_last_history_view_cancels_its_pending_page() {
    let mut fixture = PagingFixture::new(1230);
    let tail = fixture.transcript();
    let mut releases = Vec::new();
    let mut blockers = Vec::new();
    for _ in 0..2 {
        let (started_tx, started_rx) = mpsc::sync_channel(1);
        let (release_tx, release_rx) = mpsc::sync_channel(1);
        blockers.push(
            fixture
                .app
                .world()
                .resource::<BlockingRuntime>()
                .spawn_long(None, move || {
                    started_tx.send(()).unwrap();
                    let _ = release_rx.recv_timeout(Duration::from_secs(5));
                })
                .unwrap(),
        );
        started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        releases.push(release_tx);
    }
    fixture.request();
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_contract::session::history::Window>(fixture.session)
            .unwrap()
            .loading
    );
    fixture.app.world_mut().despawn(fixture.view);
    fixture.app.update();
    assert!(
        !fixture
            .app
            .world()
            .get::<vmux_contract::session::history::Window>(fixture.session)
            .unwrap()
            .loading
    );
    assert!(
        fixture
            .app
            .world()
            .get::<EntityTarget<HistoryRead>>(fixture.session)
            .is_none()
    );
    assert_eq!(fixture.transcript(), tail);
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&vmux_contract::session::history::Page>()
            .iter(fixture.app.world())
            .count(),
        0
    );
    for release in releases {
        let _ = release.send(());
    }
    drop(blockers);
}

struct FailedReadFixture {
    app: App,
    session: Entity,
    _directory: tempfile::TempDir,
    release: Vec<mpsc::SyncSender<()>>,
    _blockers: Vec<BlockingTask<()>>,
}

impl FailedReadFixture {
    fn new() -> Self {
        Self::with_cached(Vec::new())
    }

    fn with_cached(cached: Vec<vmux_api::session::Message>) -> Self {
        let directory = tempfile::tempdir().unwrap();
        let rollout = directory.path().join("sessions/2026/10/18/rollout-2026-10-18T18-16-34-01a14fcc-f46a-7c12-b000-779be98d72ae.jsonl");
        std::fs::create_dir_all(rollout.parent().unwrap()).unwrap();
        std::fs::write(&rollout, concat!(
            "{\"type\":\"session_meta\",\"payload\":{\"session_id\":\"01a14fcc-f46a-7c12-b000-779be98d72ae\",\"timestamp\":\"2026-10-18T16:16:34.454Z\",\"cwd\":\"/work/vmux\"}}\n",
            "{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"original conversation\"}]}}\n"
        )).unwrap();
        if !cached.is_empty() {
            let mut body = std::fs::read_to_string(&rollout).unwrap();
            body.push_str("{\"type\":\"response_item\",\"payload\":{\"type\":\"message\",\"role\":\"user\",\"content\":[{\"type\":\"input_text\",\"text\":\"new message after cached history\"}]}}\n");
            std::fs::write(&rollout, body).unwrap();
        }
        let workers = BlockingRuntime::default();
        let mut release = Vec::new();
        let mut blockers = Vec::new();
        for _ in 0..2 {
            let (started_tx, started_rx) = mpsc::sync_channel(1);
            let (release_tx, release_rx) = mpsc::sync_channel(1);
            blockers.push(
                workers
                    .spawn_long(None, move || {
                        started_tx.send(()).unwrap();
                        let _ = release_rx.recv_timeout(Duration::from_secs(5));
                    })
                    .unwrap(),
            );
            started_rx.recv_timeout(Duration::from_secs(2)).unwrap();
            release.push(release_tx);
        }
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
        ))
        .insert_resource(workers)
        .add_plugins((
            vmux_job::JobsPlugin,
            vmux_session::history::HistoryPlugin,
            HistoryReadPlugin,
        ));
        app.world_mut().spawn(SourcePaths {
            codex: directory.path().to_path_buf(),
            claude: directory.path().join("claude"),
            vibe: directory.path().join("vibe"),
        });
        let session = app
            .world_mut()
            .spawn((
                Session,
                SessionId("canonical".into()),
                ProviderKind("acp:codex-acp".into()),
                ProviderSessionId("01a14fcc-f46a-7c12-b000-779be98d72ae".into()),
                AcpSessionId("01a14fcc-f46a-7c12-b000-779be98d72ae".into()),
                CreatedAt(Timestamp("2026-10-18T16:16:34.454Z").parse()),
                RunState::Errored,
                vmux_contract::session::RunError("thread_active_writer".into()),
            ))
            .id();
        for (sequence, message) in cached.into_iter().enumerate() {
            app.world_mut()
                .write_message(vmux_contract::session::OperationReceived(
                    vmux_api::session::ConversationEvent {
                        event_id: vmux_api::session::EventId::new(format!("cached-{sequence}")),
                        session_id: SessionId::new("canonical"),
                        actor_id: vmux_api::session::MemberId::local(&SessionId::new("canonical")),
                        client_op_id: None,
                        server_seq: sequence as u64,
                        created_at_ms: 1,
                        reply_to: None,
                        message,
                    },
                ));
        }
        app.update();
        Self {
            app,
            session,
            _directory: directory,
            release,
            _blockers: blockers,
        }
    }

    fn finish(&mut self) -> Vec<vmux_api::session::Message> {
        for release in self.release.drain(..) {
            release.send(()).unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(3);
        while self
            .app
            .world()
            .get::<ConversationLoadPending>(self.session)
            .is_some()
        {
            assert!(
                Instant::now() < deadline,
                "provider history read did not finish"
            );
            self.app.update();
            std::thread::sleep(Duration::from_millis(2));
        }
        let session = self.session;
        self.app
            .world_mut()
            .run_system_once(move |transcripts: Transcripts| transcripts.get(session).messages)
            .unwrap()
    }

    fn native(&mut self, message: vmux_api::session::Message) -> Entity {
        let session = self.session;
        let read = self
            .app
            .world_mut()
            .run_system_once(move |versions: HistoryVersions| versions.capture(session, false))
            .unwrap()
            .unwrap();
        let mut history = HistoryReceived::messages(Vec::new(), false);
        history.entries.push((Some("stable".into()), message));
        let operation = self
            .app
            .world_mut()
            .spawn((
                ChildOf(session),
                read,
                ConversationLoadRevision(1),
                ConversationReadOutcome(Some(Ok(conversation::ReadResult {
                    path: None,
                    watch_paths: Vec::new(),
                    history,
                    cursor: 1,
                    complete: true,
                }))),
            ))
            .id();
        self.app.world_mut().entity_mut(session).insert((
            ConversationLoadPending,
            EntityTarget::<HistoryRead>::new(operation),
        ));
        self.finish();
        let kind = self
            .app
            .world()
            .get::<ProviderKind>(session)
            .unwrap()
            .clone();
        let provider = self
            .app
            .world()
            .get::<ProviderSessionId>(session)
            .unwrap()
            .clone();
        self.app
            .world_mut()
            .query::<(&ChildOf, &Name, &ProviderKind, &ProviderSessionId)>()
            .iter(self.app.world())
            .find(|(_, name, source, id)| {
                name.as_str() == "stable" && **source == kind && **id == provider
            })
            .unwrap()
            .0
            .parent()
    }
}

#[test]
fn native_history_updates_keep_the_record_identity_and_ignore_unchanged_entries() {
    let mut fixture = FailedReadFixture::new();
    fixture.finish();
    let entity = fixture.native(vmux_api::session::Message::user("first"));
    let sequence = fixture
        .app
        .world()
        .get::<vmux_contract::session::EventIdentity>(entity)
        .unwrap()
        .sequence;
    assert_eq!(
        fixture.native(vmux_api::session::Message::user("updated")),
        entity
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_contract::session::EventIdentity>(entity)
            .unwrap()
            .sequence,
        sequence
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_contract::session::MessageContent>(entity)
            .unwrap()
            .0,
        vmux_api::session::Message::user("updated")
    );
    let changed = fixture
        .app
        .world()
        .entity(entity)
        .get_ref::<vmux_contract::session::MessageContent>()
        .unwrap()
        .last_changed();
    assert_eq!(
        fixture.native(vmux_api::session::Message::user("updated")),
        entity
    );
    assert_eq!(
        fixture
            .app
            .world()
            .entity(entity)
            .get_ref::<vmux_contract::session::MessageContent>()
            .unwrap()
            .last_changed(),
        changed
    );
}

#[test]
fn failed_codex_resume_reads_the_original_history_without_replacing_its_identity() {
    let mut fixture = FailedReadFixture::new();
    assert_eq!(
        fixture.finish(),
        [vmux_api::session::Message::user("original conversation")]
    );
    assert_eq!(
        fixture.app.world().get::<RunState>(fixture.session),
        Some(&RunState::Errored)
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_contract::session::RunError>(fixture.session)
            .map(|error| error.0.as_str()),
        Some("thread_active_writer")
    );
    assert_eq!(
        fixture.app.world().get::<AcpSessionId>(fixture.session),
        Some(&AcpSessionId("01a14fcc-f46a-7c12-b000-779be98d72ae".into()))
    );
}

#[test]
fn failed_codex_resume_keeps_cached_history_and_appends_new_provider_messages() {
    let cached = vmux_api::session::Message::user("original conversation");
    let mut fixture = FailedReadFixture::with_cached(vec![cached.clone()]);
    assert_eq!(
        fixture.finish(),
        [
            cached,
            vmux_api::session::Message::user("new message after cached history")
        ]
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<ProviderKind>(fixture.session)
            .unwrap()
            .0,
        "acp:codex-acp"
    );
}

#[test]
fn local_failure_history_cannot_overwrite_a_successful_retry() {
    let mut fixture = FailedReadFixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.session)
        .insert(RunState::Idle);
    assert!(fixture.finish().is_empty());
}

#[test]
fn changing_provider_identity_discards_the_previous_read_and_file_cursor() {
    let mut fixture = FailedReadFixture::new();
    fixture.app.world_mut().entity_mut(fixture.session).insert((
        ProviderSessionId("replacement".into()),
        ConversationCursor(999),
        ConversationFile(fixture._directory.path().join("old.jsonl")),
    ));
    fixture.app.update();
    assert!(fixture.finish().is_empty());
    assert!(
        fixture
            .app
            .world()
            .get::<ConversationFile>(fixture.session)
            .is_none()
    );
    assert_ne!(
        fixture
            .app
            .world()
            .get::<ConversationCursor>(fixture.session)
            .map(|cursor| cursor.0),
        Some(999)
    );
}

#[test]
fn history_that_arrives_after_local_input_is_not_retried_as_a_new_snapshot() {
    let mut fixture = FailedReadFixture::new();
    fixture.app.world_mut().spawn((
        vmux_contract::session::ConversationEvent,
        vmux_contract::session::EventIdentity {
            event_id: vmux_api::session::EventId::new("local-event"),
            actor_id: vmux_api::session::MemberId::local(&SessionId::new("canonical")),
            client_op_id: None,
            sequence: 1,
            reply_to: None,
        },
        vmux_contract::session::MessageContent(vmux_api::session::Message::user("local")),
        CreatedAt(1),
        ChildOf(fixture.session),
    ));
    assert_eq!(
        fixture.finish(),
        [vmux_api::session::Message::user("local")]
    );
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<FailedReadRequested>(fixture.session)
            .is_none()
    );
    assert!(
        fixture
            .app
            .world_mut()
            .query::<&ConversationLoadRevision>()
            .iter(fixture.app.world())
            .next()
            .is_none()
    );
}
