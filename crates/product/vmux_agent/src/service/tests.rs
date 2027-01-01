use std::collections::VecDeque;
use std::fs;
use std::future::IntoFuture;
use std::sync::{Arc, Mutex};
use std::task::Waker;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use bevy_app::{App, TaskPoolPlugin};
use bevy_ecs::prelude::{Entity, Name};
use tokio::runtime::{Builder, Handle};
use tokio::sync::{broadcast, mpsc};
use tokio::task::JoinHandle;
use tokio::time;
use vmux_acp::{SessionRuntime, SessionWake, SessionWaker, Sessions, SpawnSession};
use vmux_api::protocol::{
    AcpSpawnWithMcp, AgentAttachment, AgentCommandResult, AgentListModels, AgentNewChat,
    AgentRequest, AgentRequestId, AgentSelectModel, ClientMessage, ServiceMessage, SharedFailure,
    SharedMessage, SharedResponse,
};
use vmux_api::session::ClientOpId;
use vmux_contract::service::Operations;
use vmux_ecs::ProcessId;
use vmux_process::Runtime;
use vmux_transport::service::{
    RemoteDriverHandle, RemoteOperationHandle, ServiceProtocolConnection, ServiceProtocolHandle,
};

use super::AcpServicePlugin;
use super::broker::AgentBroker;
use super::remote::AgentRemoteBridge;
use super::runtime::AcpService;
use super::task::{Accepted, Joined};

struct ScriptedOperations {
    replies: Mutex<VecDeque<bool>>,
    events: Mutex<Vec<&'static str>>,
}

impl ScriptedOperations {
    fn handle(self: &Arc<Self>) -> RemoteOperationHandle {
        let claim_ops = Arc::clone(self);
        let release_ops = Arc::clone(self);
        RemoteOperationHandle::from((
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
        ))
    }
}

struct RemoteFixture {
    app: App,
    owner: Entity,
    sessions: Sessions,
    processes: Runtime,
    driver: RemoteDriverHandle,
    connection: ServiceProtocolConnection,
    received: mpsc::UnboundedReceiver<ServiceMessage>,
    wake: mpsc::UnboundedReceiver<()>,
    operations: Arc<ScriptedOperations>,
}

impl RemoteFixture {
    async fn new(replies: &[bool], subscribe: bool) -> Self {
        let mut app = App::new();
        app.add_plugins((TaskPoolPlugin::default(), AcpServicePlugin));
        let (wake, wake_rx) = mpsc::unbounded_channel();
        let _process_runtime = vmux_process::RuntimeBundle::from(wake.clone());
        let processes = _process_runtime.handle.0.clone();
        let waker = Waker::from(SessionWaker(wake.clone()));
        let (sessions, receivers) = Sessions::open_with_waker(waker.clone());
        let native = (
            SessionRuntime(Handle::current()),
            SessionWake(waker),
            receivers,
        );
        let (outbound_tx, _) = broadcast::channel(128);
        let broker = AgentBroker::from((
            outbound_tx.clone(),
            Default::default(),
            Default::default(),
            Default::default(),
        ));
        let service = AcpService {
            sessions: sessions.clone(),
            broker,
            processes: processes.clone(),
            outbound: outbound_tx,
        };
        let (driver, inbox) = AgentRemoteBridge::new(service.sessions.clone(), wake.clone());
        let driver = RemoteDriverHandle::from(driver);
        let operations = Arc::new(ScriptedOperations {
            replies: Mutex::new(replies.iter().copied().collect()),
            events: Mutex::new(Vec::new()),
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
        let connection = (ServiceProtocolHandle::from(service).0)(None, outbound);
        if subscribe {
            (connection.dispatch)(ClientMessage::SubscribeAgentCommands)
                .await
                .unwrap();
        }
        Self {
            app,
            owner,
            sessions,
            processes,
            driver,
            connection,
            received,
            wake: wake_rx,
            operations,
        }
    }

    fn request(&self, request: SharedMessage) -> JoinHandle<SharedResponse> {
        let driver = self.driver.clone();
        tokio::spawn(async move { (driver.dispatch)(request).await })
    }

    fn chat(&self) -> JoinHandle<SharedResponse> {
        self.request(SharedMessage::AgentNewChat {
            request: AgentNewChat {
                client_op_id: ClientOpId::new("test-operation"),
                prompt: "Start the task".into(),
                agent_url: None,
            },
        })
    }

    async fn command(&mut self) -> (AgentRequestId, AgentRequest) {
        let timeout = time::sleep(Duration::from_secs(5));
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
        (self.connection.dispatch)(ClientMessage::AgentCommandResponse {
            request_id: id,
            result,
        })
        .await
        .unwrap();
    }

    async fn settle(&mut self, mut task: JoinHandle<SharedResponse>) -> SharedResponse {
        let timeout = time::sleep(Duration::from_secs(5));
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
        let timeout = time::sleep(Duration::from_secs(5));
        tokio::pin!(timeout);
        loop {
            self.app.update();
            if self
                .app
                .world_mut()
                .query::<&Accepted>()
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

    async fn session(&mut self) {
        let mut spawn = tokio::spawn(
            SpawnSession {
                sessions: self.sessions.clone(),
                spawn: AcpSpawnWithMcp {
                    sid: "remote-session".into(),
                    agent_id: "mock".into(),
                    command: "vmux-test-nonexistent-agent".into(),
                    args: Vec::new(),
                    env: Vec::new(),
                    cwd: "/tmp".into(),
                    anchor: ProcessId::default(),
                    mcp_command: None,
                    mcp_args: Vec::new(),
                    managed_mcp_servers: Vec::new(),
                    resume_acp_session_id: None,
                },
                processes: self.processes.clone(),
            }
            .into_future(),
        );
        let timeout = time::sleep(Duration::from_secs(5));
        tokio::pin!(timeout);
        loop {
            self.app.update();
            tokio::select! {
                result = &mut spawn => {
                    result.unwrap().unwrap();
                    break;
                }
                wake = self.wake.recv() => assert!(wake.is_some()),
                _ = &mut timeout => panic!("test ACP session did not spawn"),
            }
        }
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
    (fixture.connection.dispatch)(ClientMessage::SubscribeAgentCommands)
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
    (fixture.connection.disconnect)().await;
}

#[tokio::test]
async fn remote_canonical_model_request_reaches_the_native_broker() {
    let mut fixture = RemoteFixture::new(&[], true).await;
    let request = fixture.request(SharedMessage::AgentSelectModel {
        request: AgentSelectModel {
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
            .query::<&crate::remote_broker::Broker<AgentSelectModel>>()
            .iter(fixture.app.world())
            .count(),
        0
    );
    (fixture.connection.disconnect)().await;
}

#[test]
fn remote_shutdown_does_not_poll_an_already_joined_native_task_again() {
    let runtime = Builder::new_multi_thread().enable_all().build().unwrap();
    let mut fixture = runtime.block_on(RemoteFixture::new(&[], false));
    let request = {
        let _entered = runtime.enter();
        fixture.request(SharedMessage::AgentListModels {
            request: AgentListModels {
                sid: "missing".into(),
            },
        })
    };
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        fixture.app.update();
        if fixture
            .app
            .world_mut()
            .query::<(&Accepted, &Joined)>()
            .iter(fixture.app.world())
            .next()
            .is_some()
        {
            break;
        }
        assert!(Instant::now() < deadline);
        runtime.block_on(async {
            time::timeout(Duration::from_secs(1), fixture.wake.recv())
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
            .query::<&Accepted>()
            .iter(fixture.app.world())
            .count(),
        0
    );
    assert!(matches!(
        runtime.block_on(request).unwrap(),
        SharedResponse::Failed(SharedFailure::NoDesktop)
    ));
    runtime.block_on((fixture.connection.disconnect)());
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
            .query::<&Accepted>()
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
    (fixture.connection.disconnect)().await;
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
    (fixture.connection.disconnect)().await;
}

#[tokio::test]
async fn remote_prompt_refuses_invalid_text_and_files_outside_home() {
    let mut fixture = RemoteFixture::new(&[], false).await;
    let outside = tempfile::tempdir().unwrap();
    let path = outside.path().join("outside.txt");
    fs::write(&path, "private").unwrap();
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
        attachments: vec![AgentAttachment {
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
    (fixture.connection.disconnect)().await;
}

#[tokio::test]
async fn remote_media_returns_filtered_directory_first_results_and_png_preview() {
    let mut fixture = RemoteFixture::new(&[], false).await;
    fixture.session().await;
    let directory = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
    fs::create_dir(directory.path().join("b-folder")).unwrap();
    fs::write(directory.path().join("hidden.txt"), "excluded").unwrap();
    fs::write(directory.path().join(".hidden.png"), "excluded").unwrap();
    let bytes = STANDARD
        .decode("iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+ip1sAAAAASUVORK5CYII=")
        .unwrap();
    fs::write(directory.path().join("a-image.png"), bytes).unwrap();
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
    let png = STANDARD.decode(encoded).unwrap();
    let image = image::load_from_memory(&png).unwrap();
    assert!(
        image
            .to_rgba8()
            .pixels()
            .all(|pixel| pixel.0 == [255, 255, 255, 255])
    );
    (fixture.connection.disconnect)().await;
}
