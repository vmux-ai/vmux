use super::projection::{AcpMessage, AcpTranscriptEntry, AcpTranscripts, RecordUserMessage};
use super::*;
use bevy_ecs::prelude::{ChildOf, With};
use bevy_ecs::system::RunSystemOnce;
use std::collections::VecDeque;
use vmux_api::protocol::{
    AgentCommandResult, AgentNewChat, AgentRequest, AgentRequestId, ClientMessage, ServiceMessage,
    SharedEvent, SharedFailure, SharedMessage, SharedResponse,
};
use vmux_api::session::{ClientOpId, Message};
use vmux_contract::service::Operations;
use vmux_ecs::Order;
use vmux_transport::service::{
    RemoteDriverHandle, RemoteOperationHandle, ServiceProtocolConnection, ServiceProtocolHandle,
};

struct ScriptedOperations {
    replies: std::sync::Mutex<VecDeque<bool>>,
    events: std::sync::Mutex<Vec<&'static str>>,
}

impl ScriptedOperations {
    fn handle(self: &Arc<Self>) -> RemoteOperationHandle {
        let claim_ops = Arc::clone(self);
        let release_ops = Arc::clone(self);
        RemoteOperationHandle::new(
            move |_id| {
                let ops = Arc::clone(&claim_ops);
                Box::pin(async move {
                    ops.events.lock().unwrap().push("claim");
                    ops.replies
                        .lock()
                        .unwrap()
                        .pop_front()
                        .expect("unexpected claim")
                })
            },
            move |_id| {
                let ops = Arc::clone(&release_ops);
                Box::pin(async move {
                    ops.events.lock().unwrap().push("release");
                })
            },
        )
    }
}

struct RemoteFixture {
    app: App,
    owner: Entity,
    driver: RemoteDriverHandle,
    connection: ServiceProtocolConnection,
    received: mpsc::UnboundedReceiver<ServiceMessage>,
    wake: mpsc::UnboundedReceiver<()>,
    operations: Arc<ScriptedOperations>,
}

impl RemoteFixture {
    async fn new(replies: &[bool], subscribe: bool) -> Self {
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            crate::service::AcpServicePlugin,
        ));
        let (wake, wake_rx) = mpsc::unbounded_channel();
        let (processes, _process_runtime) = Runtime::new(wake.clone());
        let waker = AcpWake::waker(wake.clone());
        let (sessions, receivers) = AcpSessions::open_with_waker(waker.clone());
        let native = (
            AcpSessionRuntime(Handle::current()),
            AcpSessionWake(waker),
            receivers,
        );
        let (outbound_tx, _) = broadcast::channel(128);
        let broker = crate::service::broker::AgentBroker::new(
            outbound_tx.clone(),
            Default::default(),
            Default::default(),
            Default::default(),
        );
        let service = crate::service::runtime::AcpService {
            sessions,
            broker,
            processes,
            outbound: outbound_tx,
        };
        let (driver, inbox) =
            crate::service::remote::AgentRemoteBridge::new(service.sessions.clone(), wake.clone());
        let driver = RemoteDriverHandle::from(driver);
        let operations = Arc::new(ScriptedOperations {
            replies: std::sync::Mutex::new(replies.iter().copied().collect()),
            events: std::sync::Mutex::new(Vec::new()),
        });
        let owner = app
            .world_mut()
            .spawn((
                Name::new("Test remote service"),
                service.clone(),
                native,
                inbox,
                vmux_transport::Executor(Handle::current()),
                vmux_transport::Wake(wake),
                Operations(operations.handle()),
            ))
            .id();
        let (outbound, received) = mpsc::unbounded_channel();
        let mut connection = ServiceProtocolHandle::from(service).connect(outbound);
        if subscribe {
            connection
                .dispatch(ClientMessage::SubscribeAgentCommands)
                .await
                .unwrap();
        }
        Self {
            app,
            owner,
            driver,
            connection,
            received,
            wake: wake_rx,
            operations,
        }
    }

    fn request(&self, request: SharedMessage) -> tokio::task::JoinHandle<SharedResponse> {
        let driver = self.driver.clone();
        tokio::spawn(async move { driver.dispatch(request).await })
    }

    fn chat(&self) -> tokio::task::JoinHandle<SharedResponse> {
        self.request(SharedMessage::AgentNewChat {
            request: AgentNewChat {
                client_op_id: ClientOpId::new("test-operation"),
                prompt: "Start the task".into(),
                agent_url: None,
            },
        })
    }

    async fn command(&mut self) -> (AgentRequestId, AgentRequest) {
        let timeout = tokio::time::sleep(std::time::Duration::from_secs(5));
        tokio::pin!(timeout);
        loop {
            tokio::select! {
                message = self.received.recv() => {
                    if let Some(ServiceMessage::AgentRequest { request_id, request, .. }) = message { return (request_id, request); }
                }
                wake = self.wake.recv() => { assert!(wake.is_some()); self.app.update(); }
                _ = &mut timeout => panic!("remote command did not wake the owning App"),
            }
        }
    }

    async fn respond(&mut self, id: AgentRequestId, result: AgentCommandResult) {
        self.connection
            .dispatch(ClientMessage::AgentCommandResponse {
                request_id: id,
                result,
            })
            .await
            .unwrap();
    }

    async fn settle(
        &mut self,
        mut task: tokio::task::JoinHandle<SharedResponse>,
    ) -> SharedResponse {
        let timeout = tokio::time::sleep(std::time::Duration::from_secs(5));
        tokio::pin!(timeout);
        loop {
            tokio::select! {
                result = &mut task => return result.unwrap(),
                wake = self.wake.recv() => { assert!(wake.is_some()); self.app.update(); }
                _ = &mut timeout => panic!("remote completion did not wake the owning App"),
            }
        }
    }

    async fn drain_native(&mut self) {
        let timeout = tokio::time::sleep(std::time::Duration::from_secs(5));
        tokio::pin!(timeout);
        loop {
            self.app.update();
            if self
                .app
                .world_mut()
                .query::<&crate::service::task::Accepted>()
                .iter(self.app.world())
                .next()
                .is_none()
            {
                break;
            }
            tokio::select! {
                wake = self.wake.recv() => assert!(wake.is_some()),
                _ = &mut timeout => panic!("native remote IO did not drain"),
            }
        }
    }

    fn session(&mut self) {
        let (stream, _stream_rx) = broadcast::channel(4);
        let (wake, _wake_rx) = mpsc::unbounded_channel();
        let (processes, _process_runtime) = Runtime::new(wake);
        let shared = Arc::new(AcpShared::new(
            "remote-session".into(),
            PathBuf::from("/tmp"),
            ProcessId::default(),
            stream,
            processes,
        ));
        let (prompt_tx, _prompt_rx) = mpsc::unbounded_channel();
        let (approval_tx, _approval_rx) = mpsc::unbounded_channel();
        let (config_tx, _config_rx) = mpsc::unbounded_channel();
        let (cancel_tx, _cancel_rx) = mpsc::unbounded_channel();
        let (close_tx, _close_rx) = mpsc::unbounded_channel();
        self.app.world_mut().spawn((
            SessionId("remote-session".into()),
            AcpSessionShared(shared),
            AcpSessionCwd(PathBuf::from("/tmp")),
            AcpStartupReady,
            AcpProjectionOrder::default(),
            (
                AcpPromptInput(prompt_tx),
                AcpApprovalInput(approval_tx),
                AcpConfigInput(config_tx),
                AcpCancelInput(cancel_tx),
                AcpCloseInput(close_tx),
            ),
            AcpSessionAgent("mock".into()),
            CreatedAt(1),
            AcpAgentName::default(),
            AcpSessionConfigs::default(),
            AcpRunState(AgentRunStatus::Idle),
            AcpApprovalState::default(),
            AcpHistoryReplay::default(),
        ));
    }
}

#[tokio::test]
async fn remote_failed_chat_releases_before_retry_and_success_blocks_duplicate() {
    let mut fixture = RemoteFixture::new(&[true, true, false], false).await;
    let failed = fixture.chat();
    assert!(matches!(
        fixture.settle(failed).await,
        SharedResponse::Failed(SharedFailure::NoDesktop)
    ));
    assert_eq!(
        *fixture.operations.events.lock().unwrap(),
        ["claim", "release"]
    );
    fixture
        .connection
        .dispatch(ClientMessage::SubscribeAgentCommands)
        .await
        .unwrap();
    let retry = fixture.chat();
    let (id, request) = fixture.command().await;
    assert_eq!(request.id, "agent_new_chat@1");
    fixture.respond(id, AgentCommandResult::Ok).await;
    assert!(matches!(fixture.settle(retry).await, SharedResponse::Ok));
    let duplicate = fixture.chat();
    assert!(matches!(
        fixture.settle(duplicate).await,
        SharedResponse::AlreadyApplied
    ));
    assert_eq!(
        *fixture.operations.events.lock().unwrap(),
        ["claim", "release", "claim", "claim"]
    );
    assert!(fixture.received.try_recv().is_err());
    fixture.connection.disconnect().await;
}

#[tokio::test]
async fn remote_canonical_model_request_reaches_the_native_broker() {
    let mut fixture = RemoteFixture::new(&[], true).await;
    let request = fixture.request(SharedMessage::AgentSelectModel {
        request: vmux_api::protocol::AgentSelectModel {
            sid: "target-session".into(),
            model_id: "provider-model".into(),
        },
    });
    let (id, envelope) = fixture.command().await;
    assert_eq!(envelope.id, "agent_select_model@1");
    assert_eq!(
        envelope.body,
        br#"{"sid":"target-session","model_id":"provider-model"}"#
    );
    fixture
        .respond(id, AgentCommandResult::Error("not offered".into()))
        .await;
    assert!(matches!(
        fixture.settle(request).await,
        SharedResponse::Failed(SharedFailure::Invalid)
    ));
    assert!(fixture.operations.events.lock().unwrap().is_empty());
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&crate::remote::Response>()
            .iter(fixture.app.world())
            .count(),
        0
    );
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&crate::remote_broker::Broker<vmux_api::protocol::AgentSelectModel>>()
            .iter(fixture.app.world())
            .count(),
        0
    );
    fixture.connection.disconnect().await;
}

#[test]
fn remote_shutdown_does_not_poll_an_already_joined_native_task_again() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let mut fixture = runtime.block_on(RemoteFixture::new(&[], false));
    let request = {
        let _entered = runtime.enter();
        fixture.request(SharedMessage::AgentListModels {
            request: vmux_api::protocol::AgentListModels {
                sid: "missing".into(),
            },
        })
    };
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        fixture.app.update();
        if fixture
            .app
            .world_mut()
            .query::<(
                &crate::service::task::Accepted,
                &crate::service::task::Joined,
            )>()
            .iter(fixture.app.world())
            .next()
            .is_some()
        {
            break;
        }
        assert!(std::time::Instant::now() < deadline);
        runtime.block_on(async {
            tokio::time::timeout(std::time::Duration::from_secs(1), fixture.wake.recv())
                .await
                .unwrap()
                .unwrap();
        });
    }
    fixture.app.world_mut().run_schedule(vmux_ecs::Shutdown);
    fixture
        .app
        .world_mut()
        .run_schedule(vmux_ecs::ShutdownComplete);
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&crate::service::task::Accepted>()
            .iter(fixture.app.world())
            .count(),
        0
    );
    assert!(matches!(
        runtime.block_on(request).unwrap(),
        SharedResponse::Failed(SharedFailure::NoDesktop)
    ));
    runtime.block_on(fixture.connection.disconnect());
}

#[tokio::test]
async fn remote_owner_retirement_retains_broker_io_until_failure_cleanup() {
    let mut fixture = RemoteFixture::new(&[true], true).await;
    let request = fixture.chat();
    let (id, _) = fixture.command().await;
    fixture.app.world_mut().despawn(fixture.owner);
    assert_eq!(
        fixture
            .app
            .world_mut()
            .query::<&crate::service::task::Accepted>()
            .iter(fixture.app.world())
            .count(),
        1
    );
    fixture
        .respond(id, AgentCommandResult::Error("retired".into()))
        .await;
    assert!(matches!(
        fixture.settle(request).await,
        SharedResponse::Failed(SharedFailure::NoDesktop)
    ));
    fixture.drain_native().await;
    assert_eq!(
        *fixture.operations.events.lock().unwrap(),
        ["claim", "release"]
    );
    fixture.connection.disconnect().await;
}

#[tokio::test]
async fn remote_caller_disappearance_does_not_abandon_claim_cleanup() {
    let mut fixture = RemoteFixture::new(&[true], true).await;
    let request = fixture.chat();
    let (id, _) = fixture.command().await;
    request.abort();
    let _ = request.await;
    fixture
        .respond(id, AgentCommandResult::Error("refused".into()))
        .await;
    fixture.drain_native().await;
    assert_eq!(
        *fixture.operations.events.lock().unwrap(),
        ["claim", "release"]
    );
    fixture.connection.disconnect().await;
}

#[tokio::test]
async fn remote_prompt_refuses_invalid_text_and_files_outside_home() {
    let mut fixture = RemoteFixture::new(&[], false).await;
    let outside = tempfile::tempdir().unwrap();
    let path = outside.path().join("outside.txt");
    std::fs::write(&path, "private").unwrap();
    let oversized = fixture.request(SharedMessage::AgentInput {
        sid: "missing".into(),
        text: "x".repeat(64 * 1024 + 1),
        context: None,
        attachments: Vec::new(),
        preferred_mode: None,
    });
    assert!(matches!(
        fixture.settle(oversized).await,
        SharedResponse::Failed(SharedFailure::Invalid)
    ));
    let outside = fixture.request(SharedMessage::AgentInput {
        sid: "missing".into(),
        text: "Read this".into(),
        context: None,
        attachments: vec![vmux_api::protocol::AgentAttachment {
            path: path.to_string_lossy().into_owned(),
            name: "untrusted".into(),
            mime_type: "untrusted".into(),
            size: 0,
        }],
        preferred_mode: None,
    });
    assert!(matches!(
        fixture.settle(outside).await,
        SharedResponse::Failed(SharedFailure::Invalid)
    ));
    fixture.connection.disconnect().await;
}

#[tokio::test]
async fn remote_media_returns_filtered_directory_first_results_and_png_preview() {
    let mut fixture = RemoteFixture::new(&[], false).await;
    fixture.session();
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    std::fs::create_dir(directory.path().join("b-folder")).unwrap();
    std::fs::write(directory.path().join("hidden.txt"), "excluded").unwrap();
    std::fs::write(directory.path().join(".hidden.png"), "excluded").unwrap();
    let bytes = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=").unwrap();
    std::fs::write(directory.path().join("a-image.png"), bytes).unwrap();
    let request = fixture.request(SharedMessage::AgentListMedia {
        sid: "remote-session".into(),
        query: directory.path().to_string_lossy().into_owned(),
    });
    let SharedResponse::Media(entries) = fixture.settle(request).await else {
        panic!("missing media projection");
    };
    assert_eq!(
        entries
            .iter()
            .map(|entry| entry.name.as_str())
            .collect::<Vec<_>>(),
        ["b-folder", "a-image.png"]
    );
    assert!(entries[0].is_dir);
    let encoded = entries[1]
        .preview_data_url
        .strip_prefix("data:image/png;base64,")
        .unwrap();
    let png = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, encoded).unwrap();
    let image = image::load_from_memory(&png).unwrap();
    assert!(
        image
            .to_rgba8()
            .pixels()
            .all(|pixel| pixel.0 == [255, 255, 255, 255])
    );
    fixture.connection.disconnect().await;
}

#[test]
fn subscriptions_receive_no_empty_snapshot_while_history_is_replaying() {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    let _entered = runtime.enter();
    let mut app = App::new();
    app.add_plugins(crate::service::AcpServicePlugin);
    let (wake, _wake_rx) = mpsc::unbounded_channel();
    let (processes, _process_runtime) = Runtime::new(wake.clone());
    let waker = AcpWake::waker(wake);
    let (_sessions, receivers) = AcpSessions::open_with_waker(waker.clone());
    app.world_mut().spawn((
        AcpSessionRuntime(Handle::current()),
        AcpSessionWake(waker),
        receivers,
    ));
    let (stream, _receiver) = broadcast::channel(4);
    let shared = Arc::new(AcpShared::new(
        "session".into(),
        PathBuf::from("/tmp"),
        ProcessId::default(),
        stream,
        processes,
    ));
    let session = app
        .world_mut()
        .spawn((
            SessionId("session".into()),
            AcpSessionShared(shared),
            AcpProjectionOrder::default(),
            AcpAgentName::default(),
            AcpSessionConfigs::default(),
            AcpRunState(AgentRunStatus::Idle),
            AcpHistoryReplay { active: true },
        ))
        .id();
    app.world_mut().trigger(RecordUserMessage {
        session,
        text: "restored".into(),
        attachments: Vec::new(),
    });
    let (response, mut receiver) = oneshot::channel();
    app.world_mut().spawn(SnapshotAcpSession {
        sid: "session".into(),
        response: Some(response),
    });
    app.update();
    assert!(receiver.try_recv().unwrap().is_none());
    app.world_mut()
        .get_mut::<AcpHistoryReplay>(session)
        .unwrap()
        .active = false;
    let (response, mut receiver) = oneshot::channel();
    app.world_mut().spawn(SnapshotAcpSession {
        sid: "session".into(),
        response: Some(response),
    });
    app.update();
    assert!(
        matches!(receiver.try_recv().unwrap(), Some(ServiceMessage::Shared(SharedEvent::AgentMessagesSnapshot { messages, .. })) if matches!(messages.as_slice(), [Message::User { text, .. }] if text == "restored"))
    );
}

#[test]
fn accepted_user_input_is_projected_before_agent_startup() {
    let mut app = App::new();
    app.add_plugins(AcpRuntimePlugin);
    let (prompt_tx, mut prompt_rx) = mpsc::unbounded_channel();
    let (stream_tx, mut stream_rx) = broadcast::channel(4);
    let (wake, _wake_rx) = mpsc::unbounded_channel();
    let (processes, _process_runtime) = Runtime::new(wake);
    let shared = Arc::new(AcpShared::new(
        "s1".into(),
        PathBuf::from("/tmp"),
        ProcessId::default(),
        stream_tx,
        processes,
    ));
    let session = app
        .world_mut()
        .spawn((
            SessionId("s1".into()),
            AcpPromptInput(prompt_tx),
            AcpSessionShared(shared),
            AcpSessionCwd(PathBuf::from("/tmp")),
            AcpProjectionOrder::default(),
        ))
        .id();
    app.world_mut().spawn(SendAcpPrompt {
        sid: "s1".into(),
        text: "hello".into(),
        context: None,
        attachments: Vec::new(),
        preferred_mode: None,
        response: None,
    });

    app.update();

    assert!(matches!(prompt_rx.try_recv(), Ok(AcpPromptCommand { text, .. }) if text == "hello"));
    let messages = app
        .world_mut()
        .run_system_once(
            move |transcripts: Query<(&ChildOf, &Order, &AcpMessage), With<AcpTranscriptEntry>>| {
                AcpTranscripts(&transcripts).messages(session)
            },
        )
        .unwrap();
    assert!(matches!(
        messages.as_slice(),
        [Message::User { text, .. }] if text == "hello"
    ));
    assert!(matches!(
        stream_rx.try_recv(),
        Ok(ServiceMessage::Shared(SharedEvent::AgentMessagesSnapshot { messages, .. }))
            if matches!(messages.as_slice(), [Message::User { text, .. }] if text == "hello")
    ));
}
