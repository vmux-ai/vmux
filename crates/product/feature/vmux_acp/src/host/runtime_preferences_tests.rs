use bevy_ecs::system::RunSystemOnce;

use super::tests::TestSession;
use super::*;

#[test]
fn mode_load_failure_is_visible_and_retry_dispatches_the_retained_prompt_once() {
    let directory = tempfile::tempdir().unwrap();
    std::fs::write(directory.path().join("agent-modes.json"), "{").unwrap();
    let mut app = App::new();
    app.add_plugins((
        bevy_app::TaskPoolPlugin::default(),
        vmux_feature::RegistryPlugin,
        vmux_job::JobsPlugin,
        vmux_tool::io::ObservationIoPlugin,
        vmux_os::installer::activation::PackageActivationPlugin,
        vmux_session::QueuePlugin,
        vmux_session::preferences::PreferencesPlugin,
        super::RuntimePlugin,
    ));
    app.world_mut()
        .write_message(vmux_contract::session::preferences::ProfileRequested(
            directory.path().to_path_buf(),
        ));
    let session = app
        .world_mut()
        .spawn((
            TestSession::bundle("one", "load-error", directory.path()),
            RunState::Idle,
            vmux_contract::session::PromptQueue::default(),
            AcpSpawnQueued,
        ))
        .id();
    app.world_mut()
        .run_system_once(move |mut queues: QueuedPrompts| {
            queues.enqueue(session, "retained".into(), Vec::new(), false);
        })
        .unwrap();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    loop {
        app.update();
        if matches!(
            app.world().get::<RunState>(session),
            Some(RunState::Errored)
        ) {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "mode loading failure did not reach session state"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
    assert_eq!(
        app.world_mut()
            .run_system_once(move |queues: vmux_contract::session::QueuedPromptReads| {
                queues.visible(session).len()
            })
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
    std::fs::write(
        directory.path().join("agent-modes.json"),
        r#"{"one":{"selected":"ask","modes":[]}}"#,
    )
    .unwrap();
    app.world_mut()
        .write_message(vmux_contract::session::preferences::RetryPreferences {
            kind: vmux_contract::session::preferences::Kind::Modes,
        });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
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
            std::time::Instant::now() < deadline,
            "retained prompt did not recover after preference retry"
        );
        std::thread::sleep(std::time::Duration::from_millis(1));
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
