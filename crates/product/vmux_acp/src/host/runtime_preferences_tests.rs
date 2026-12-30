use std::time::{Duration, Instant};
use std::{fs, thread};

use bevy_ecs::system::RunSystemOnce;
use vmux_contract::session::preferences;
use vmux_contract::session::{PromptQueue, QueuedPromptReads};
use vmux_os::installer::activation::PackageActivationPlugin;
use vmux_session::preferences::PreferencesPlugin;
use vmux_tool::io::ObservationIoPlugin;

use super::tests::TestSession;
use super::*;

#[test]
fn mode_load_failure_is_visible_and_retry_dispatches_the_retained_prompt_once() {
    let directory = tempfile::tempdir().unwrap();
    fs::write(directory.path().join("agent-modes.json"), "{").unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_manifest::RegistryPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        PackageActivationPlugin,
        vmux_session::QueuePlugin,
        PreferencesPlugin,
        super::RuntimePlugin,
    ));
    app.world_mut().write_message(preferences::ProfileRequested(
        directory.path().to_path_buf(),
    ));
    let session = app
        .world_mut()
        .spawn((
            TestSession::bundle("one", "load-error", directory.path()),
            RunState::Idle,
            PromptQueue::default(),
            AcpSpawnQueued,
        ))
        .id();
    app.world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| {
            queues.enqueue(session, "retained".into(), Vec::new(), false);
        })
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        app.update();
        if matches!(
            app.world().get::<RunState>(session),
            Some(RunState::Errored)
        ) {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "mode loading failure did not reach session state"
        );
        thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(
        app.world_mut()
            .run_system_once(move |queues: QueuedPromptReads| { queues.visible(session).len() })
            .unwrap(),
        1
    );
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .count(),
        0
    );
    fs::write(
        directory.path().join("agent-modes.json"),
        r#"{"one":{"selected":"ask","modes":[]}}"#,
    )
    .unwrap();
    app.world_mut()
        .write_message(preferences::RetryPreferences {
            kind: preferences::Kind::Modes,
        });
    let deadline = Instant::now() + Duration::from_secs(5);
    let requests = loop {
        app.update();
        let requests = app
            .world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .collect::<Vec<_>>();
        if !requests.is_empty() {
            break requests;
        }
        assert!(
            Instant::now() < deadline,
            "retained prompt did not recover after preference retry"
        );
        thread::sleep(Duration::from_millis(1));
    };
    assert!(
        matches!(requests.as_slice(), [ServiceRequest(ClientMessage::Shared(SharedMessage::AgentInput { sid, text, preferred_mode: Some(mode), .. }))] if sid == "load-error" && text == "retained" && mode == "ask")
    );
    assert!(app.world().get::<PreferencesBlocked>(session).is_none());
    assert!(
        app.world_mut()
            .run_system_once(move |queues: QueuedPrompts| queues.empty(session))
            .unwrap()
    );
    app.update();
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<ServiceRequest>>()
            .drain()
            .count(),
        0
    );
}
