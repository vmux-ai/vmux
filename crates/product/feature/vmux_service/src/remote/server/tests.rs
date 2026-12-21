use super::*;
use crate::host::server::{
    Daemon, ExitSignal, ServiceDaemonPlugin, SocketListener, TrustedDesktop,
};
use std::time::{Duration, Instant};
use tokio::sync::mpsc;
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_transport::service::ServiceConnection;
use vmux_transport::service_peer::CodeRequirement;

struct Fixture {
    app: App,
    root: Entity,
    connection: Arc<ServiceConnection>,
    exited: mpsc::Receiver<()>,
    _directory: tempfile::TempDir,
}

impl Fixture {
    async fn new() -> Self {
        let directory = tempfile::tempdir().unwrap();
        let socket = directory.path().join("service.sock");
        let listener = tokio::net::UnixListener::bind(&socket).unwrap();
        let binary = std::env::current_exe().unwrap();
        let (wake, _wakes) = mpsc::unbounded_channel();
        let (exit, exited) = mpsc::channel(1);
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            (
                vmux_feature::FeaturePlugin,
                vmux_feature::clock::ClockPlugin,
            ),
            ServiceDaemonPlugin,
        ));
        let root = app
            .world_mut()
            .spawn((
                Daemon,
                SocketListener(Some(listener)),
                ExitSignal(exit),
                Executor(tokio::runtime::Handle::current()),
                vmux_ecs::service::Wake(wake),
                TrustedDesktop::for_binary(&binary).unwrap(),
            ))
            .id();
        app.update();
        app.world_mut()
            .entity_mut(root)
            .insert(Remote(Some(Arc::new(
                crate::remote::quic::live::ClosedRemote,
            ))));
        app.update();
        assert!(
            app.world().get::<ObservationSource>(root).is_some(),
            "fixture must register a real remote runtime before connecting"
        );
        let requirement = CodeRequirement::for_binary(&binary).unwrap();
        let connection =
            ServiceConnection::connect_checked(&socket, &requirement, unsafe { libc::geteuid() })
                .await
                .unwrap();
        Self {
            app,
            root,
            connection: Arc::new(connection),
            exited,
            _directory: directory,
        }
    }

    async fn receive(&mut self) -> ServiceMessage {
        let connection = self.connection.clone();
        let received = tokio::spawn(async move { connection.recv().await.unwrap().unwrap() });
        let until = Instant::now() + Duration::from_secs(5);
        while !received.is_finished() {
            self.app.update();
            assert!(
                Instant::now() < until,
                "native observation was not delivered"
            );
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        received.await.unwrap()
    }

    async fn stop(mut self) {
        self.connection
            .send(&ClientMessage::Shutdown)
            .await
            .unwrap();
        loop {
            if matches!(self.receive().await, ServiceMessage::ProcessList { .. }) {
                break;
            }
        }
        self.exited.recv().await.unwrap();
        self.app.update();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_observed_stop_waits_for_owned_io_and_preserves_unrelated_local_work() {
    let mut fixture = Fixture::new().await;
    let local = fixture
        .app
        .world_mut()
        .spawn((Name::new("Unrelated local Session"), ChildOf(fixture.root)))
        .id();
    let (finish, waiting) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(async move {
        let _ = waiting.await;
    });
    let dialer = fixture
        .app
        .world_mut()
        .spawn((
            Name::new("Accepted remote IO"),
            Dialer,
            ChildOf(fixture.root),
            TokioTask::new(task),
        ))
        .id();
    fixture.app.update();
    fixture
        .connection
        .send(&ClientMessage::SubscribeRemoteObservations)
        .await
        .unwrap();
    let ServiceMessage::RemoteObserved(stopping) = fixture.receive().await else {
        panic!("native stopping observation required")
    };
    assert_eq!(stopping.phase, RemotePhase::Stopping);
    assert!(
        !fixture
            .app
            .world()
            .get::<TokioTask>(dialer)
            .unwrap()
            .is_finished()
    );
    finish.send(()).unwrap();
    let ServiceMessage::RemoteObserved(stopped) = fixture.receive().await else {
        panic!("native stopped observation required")
    };
    assert_eq!(stopped.epoch, stopping.epoch);
    assert!(stopped.revision > stopping.revision);
    assert_eq!(stopped.phase, RemotePhase::Disabled);
    assert!(fixture.app.world().get_entity(dialer).is_err());
    assert!(fixture.app.world().get_entity(local).is_ok());
    fixture.stop().await;
}

struct DataDirGuard(Option<std::ffi::OsString>);

impl DataDirGuard {
    fn set(path: &std::path::Path) -> Self {
        let previous = std::env::var_os("VMUX_DATA_DIR");
        unsafe { std::env::set_var("VMUX_DATA_DIR", path) };
        Self(previous)
    }
}

impl Drop for DataDirGuard {
    fn drop(&mut self) {
        match self.0.take() {
            Some(previous) => unsafe { std::env::set_var("VMUX_DATA_DIR", previous) },
            None => unsafe { std::env::remove_var("VMUX_DATA_DIR") },
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial_test::serial]
async fn unentitled_dialer_surfaces_unentitled_phase_and_stops_retrying() {
    let mut fixture = Fixture::new().await;
    let _data_dir = DataDirGuard::set(fixture._directory.path());
    let paths = crate::RemotePaths::current();
    if let Some(parent) = paths.state().parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(paths.state(), b"enabled\n").unwrap();
    let device_id = vmux_transport::DeviceId::new(uuid::Uuid::new_v4().to_string());
    crate::AccountRelayCredentialIo::write_at(
        &paths.relay_assertion(),
        &device_id,
        "a1.deadbeef.cafebabe",
    )
    .unwrap();
    let credential = AccountRelayCredential::read_current().expect("written credential");
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.root)
        .insert(credential);
    fixture.app.world_mut().spawn((
        Live,
        Decision {
            value: true,
            details: vmux_feature::flag::Details {
                variant: None,
                reason: vmux_feature::flag::Reason::Default,
                source: vmux_feature::flag::Source::Default,
                snapshot: None,
                context_generation: 0,
                declaration_expiry: None,
                retained_revision: None,
            },
        },
    ));
    let publisher = fixture
        .app
        .world()
        .get::<RemoteSessionPublisher>(fixture.root)
        .unwrap()
        .0
        .clone();
    publisher.mark_unentitled();
    let finished = tokio::spawn(async {});
    let dialer = fixture
        .app
        .world_mut()
        .spawn((
            Name::new("Unentitled dialer"),
            Dialer,
            ChildOf(fixture.root),
            TokioTask::new(finished),
        ))
        .id();
    let until = Instant::now() + Duration::from_secs(5);
    while fixture.app.world().get_entity(dialer).is_ok() {
        fixture.app.update();
        assert!(Instant::now() < until, "dialer was not retired");
        tokio::time::sleep(Duration::from_millis(1)).await;
    }
    fixture.app.update();
    fixture
        .connection
        .send(&ClientMessage::SubscribeRemoteObservations)
        .await
        .unwrap();
    let ServiceMessage::RemoteObserved(observed) = fixture.receive().await else {
        panic!("native unentitled observation required")
    };
    assert_eq!(observed.phase, RemotePhase::Unentitled);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<UnentitledAssertion>(fixture.root)
            .map(|refused| refused.0.as_str()),
        Some("a1.deadbeef.cafebabe")
    );
    fixture.app.update();
    assert!(
        fixture
            .app
            .world_mut()
            .query_filtered::<Entity, With<Dialer>>()
            .iter(fixture.app.world())
            .next()
            .is_none(),
        "dialer must not respawn for the same unentitled assertion"
    );
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial_test::serial]
async fn rotating_account_relay_credential_retires_active_dialer_and_spawns_fresh_one() {
    let mut fixture = Fixture::new().await;
    let _data_dir = DataDirGuard::set(fixture._directory.path());
    let paths = crate::RemotePaths::current();
    if let Some(parent) = paths.state().parent() {
        std::fs::create_dir_all(parent).unwrap();
    }
    std::fs::write(paths.state(), b"enabled\n").unwrap();
    let device_id = vmux_transport::DeviceId::new(uuid::Uuid::new_v4().to_string());
    crate::AccountRelayCredentialIo::write_at(
        &paths.relay_assertion(),
        &device_id,
        "a1.aaaa1111.bbbb2222",
    )
    .unwrap();
    fixture.app.world_mut().spawn((
        Live,
        Decision {
            value: true,
            details: vmux_feature::flag::Details {
                variant: None,
                reason: vmux_feature::flag::Reason::Default,
                source: vmux_feature::flag::Source::Default,
                snapshot: None,
                context_generation: 0,
                declaration_expiry: None,
                retained_revision: None,
            },
        },
    ));
    let (liveness_tx, liveness_rx) = watch::channel(true);
    let authorizations = fixture
        .app
        .world()
        .get::<RemoteAuthorizations>(fixture.root)
        .unwrap()
        .clone();
    let remote = fixture
        .app
        .world()
        .get::<RemoteHandler>(fixture.root)
        .unwrap()
        .0
        .clone();
    let sessions = fixture
        .app
        .world()
        .get::<RemoteSessionPublisher>(fixture.root)
        .unwrap()
        .0
        .clone();
    let old_state = RemoteState {
        device_id: device_id.clone(),
        relay_token: Arc::from("a1.aaaa1111.bbbb2222"),
        authorizations,
        remote,
        sessions,
    };
    let old_task = tokio::spawn(async move {
        crate::remote::quic_dialer::RemoteDialer::stopped(liveness_rx).await;
    });
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.root)
        .insert(RemoteLiveness(liveness_tx));
    let old_dialer = fixture
        .app
        .world_mut()
        .spawn((
            Name::new("Active stale dialer"),
            Dialer,
            ChildOf(fixture.root),
            old_state,
            TokioTask::new(old_task),
        ))
        .id();
    fixture.app.update();
    assert!(fixture.app.world().get_entity(old_dialer).is_ok());

    crate::AccountRelayCredentialIo::write_at(
        &paths.relay_assertion(),
        &device_id,
        "a1.cccc3333.dddd4444",
    )
    .unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    let fresh_token = loop {
        fixture.app.update();
        let world = fixture.app.world_mut();
        let current = world
            .query_filtered::<(Entity, &RemoteState), With<Dialer>>()
            .iter(world)
            .find(|(entity, _)| *entity != old_dialer)
            .map(|(_, state)| state.relay_token.to_string());
        if let Some(token) = current {
            break token;
        }
        assert!(
            Instant::now() < until,
            "stale dialer was not replaced after credential rotation"
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    };
    assert_eq!(fresh_token, "a1.cccc3333.dddd4444");
    assert!(fixture.app.world().get_entity(old_dialer).is_err());

    std::fs::write(paths.state(), b"disabled\n").unwrap();
    fixture.app.update();
    fixture.stop().await;
}
