use bevy_ecs::prelude::{ChildOf, With};
use bevy_ecs::system::RunSystemOnce;
use tokio::runtime::Builder;
use vmux_api::protocol::{ServiceMessage, SharedEvent};
use vmux_api::session::Message;
use vmux_ecs::Order;

use super::projection::{AcpMessage, AcpTranscriptEntry, AcpTranscripts, RecordUserMessage};
use super::*;

#[test]
fn subscriptions_receive_no_empty_snapshot_while_history_is_replaying() {
    let runtime = Builder::new_current_thread().enable_all().build().unwrap();
    let _entered = runtime.enter();
    let mut app = App::new();
    app.add_plugins(AcpPlugin);
    let (wake, _wake_rx) = mpsc::unbounded_channel();
    let _process_runtime = vmux_process::RuntimeBundle::from(wake.clone());
    let processes = _process_runtime.handle.0.clone();
    let waker = Waker::from(SessionWaker(wake));
    let (_sessions, receivers) = Sessions::open_with_waker(waker.clone());
    app.world_mut().spawn((
        SessionRuntime(Handle::current()),
        SessionWake(waker),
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
    app.add_plugins(AcpPlugin);
    let (prompt_tx, mut prompt_rx) = mpsc::unbounded_channel();
    let (stream_tx, mut stream_rx) = broadcast::channel(4);
    let (wake, _wake_rx) = mpsc::unbounded_channel();
    let _process_runtime = vmux_process::RuntimeBundle::from(wake);
    let processes = _process_runtime.handle.0.clone();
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
                Vec::from(AcpTranscripts(&transcripts, session))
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
