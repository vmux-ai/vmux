use std::env;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use tokio::net::UnixListener;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};
use tokio::time;
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_flag::SystemClock;
use vmux_flag::flag::{Details, Reason, Source};
use vmux_test::TempDir;
use vmux_transport::service::{
    CheckedServiceConnect, RemoteDriverHandle, ServiceConnection, ServiceConnectionRecv,
    ServiceConnectionSend,
};
use vmux_transport::service_peer::CodeRequirement;

use super::*;
use crate::host::server::{
    Daemon, ExitSignal, ServiceDaemonPlugin, SocketListener, TrustedDesktop,
};
use crate::remote::quic::UnentitledMarked;
use crate::remote::quic::live::ClosedRemote;
use crate::remote::quic_dialer::RemoteStopped;
use crate::storage::credential::AccountRelayCredentialWritten;

struct Fixture {
    app: App,
    root: Entity,
    connection: Arc<ServiceConnection>,
    exited: mpsc::Receiver<()>,
    _directory: TempDir,
}

impl Fixture {
    async fn new() -> Self {
        let directory = TempDir::new("vmux-svc-remote").unwrap();
        let socket = directory.join("service.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let binary = env::current_exe().unwrap();
        let (wake, _wakes) = mpsc::unbounded_channel();
        let (exit, exited) = mpsc::channel(1);
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_flag::RuntimePlugin,
            ServiceDaemonPlugin,
        ));
        app.world_mut()
            .spawn((Name::new("Flag system clock"), SystemClock));
        let root = app
            .world_mut()
            .spawn((
                Daemon,
                SocketListener(Some(listener)),
                ExitSignal(exit),
                Executor(Handle::current()),
                vmux_transport::Wake(wake),
                TrustedDesktop::try_from(binary.as_path()).unwrap(),
            ))
            .id();
        app.update();
        app.world_mut()
            .entity_mut(root)
            .insert(Remote(Some(RemoteDriverHandle::from(ClosedRemote))));
        app.update();
        assert!(
            app.world().get::<ObservationSource>(root).is_some(),
            "fixture must register a real remote runtime before connecting"
        );
        let requirement = CodeRequirement::try_from(binary.as_path()).unwrap();
        let connection = CheckedServiceConnect {
            path: &socket,
            requirement: &requirement,
            uid: unsafe { libc::geteuid() },
        }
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
        let received =
            tokio::spawn(async move { ServiceConnectionRecv(&connection).await.unwrap().unwrap() });
        let until = Instant::now() + Duration::from_secs(5);
        while !received.is_finished() {
            self.app.update();
            assert!(
                Instant::now() < until,
                "native observation was not delivered"
            );
            time::sleep(Duration::from_millis(1)).await;
        }
        received.await.unwrap()
    }

    async fn stop(mut self) {
        ServiceConnectionSend {
            connection: &self.connection,
            message: &ClientMessage::Shutdown,
        }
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
    let (finish, waiting) = oneshot::channel();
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
            AsyncTaskHandle::from(task),
        ))
        .id();
    fixture.app.update();
    ServiceConnectionSend {
        connection: &fixture.connection,
        message: &ClientMessage::SubscribeRemoteObservations,
    }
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
            .get::<AsyncTaskHandle>(dialer)
            .unwrap()
            .0
            .as_ref()
            .is_none_or(|handle| handle.is_finished())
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

struct DataDirGuard(Option<OsString>);

impl DataDirGuard {
    fn set(path: &Path) -> Self {
        let previous = env::var_os("VMUX_DATA_DIR");
        unsafe { env::set_var("VMUX_DATA_DIR", path) };
        Self(previous)
    }
}

impl Drop for DataDirGuard {
    fn drop(&mut self) {
        match self.0.take() {
            Some(previous) => unsafe { env::set_var("VMUX_DATA_DIR", previous) },
            None => unsafe { env::remove_var("VMUX_DATA_DIR") },
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[serial_test::serial]
async fn unentitled_dialer_surfaces_unentitled_phase_and_stops_retrying() {
    let mut fixture = Fixture::new().await;
    let _data_dir = DataDirGuard::set(fixture._directory.path());
    let paths = crate::RemotePaths::default();
    if let Some(parent) = paths.state.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&paths.state, b"enabled\n").unwrap();
    let device_id = vmux_transport::DeviceId::from(uuid::Uuid::new_v4().to_string());
    let _ = AccountRelayCredentialWritten::try_from((
        paths.relay_assertion.as_path(),
        &device_id,
        "a1.deadbeef.cafebabe",
    ))
    .unwrap();
    let credential = CurrentAccountRelayCredential::from(())
        .0
        .expect("written credential");
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.root)
        .insert(credential);
    fixture.app.world_mut().spawn((
        Live,
        Decision {
            value: true,
            details: Details {
                variant: None,
                reason: Reason::Default,
                source: Source::Default,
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
    let _ = UnentitledMarked::from(&publisher);
    let finished = tokio::spawn(async {});
    let dialer = fixture
        .app
        .world_mut()
        .spawn((
            Name::new("Unentitled dialer"),
            Dialer,
            ChildOf(fixture.root),
            AsyncTaskHandle::from(finished),
        ))
        .id();
    let until = Instant::now() + Duration::from_secs(5);
    while fixture.app.world().get_entity(dialer).is_ok() {
        fixture.app.update();
        assert!(Instant::now() < until, "dialer was not retired");
        time::sleep(Duration::from_millis(1)).await;
    }
    fixture.app.update();
    ServiceConnectionSend {
        connection: &fixture.connection,
        message: &ClientMessage::SubscribeRemoteObservations,
    }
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
    let paths = crate::RemotePaths::default();
    if let Some(parent) = paths.state.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(&paths.state, b"enabled\n").unwrap();
    let device_id = vmux_transport::DeviceId::from(uuid::Uuid::new_v4().to_string());
    let _ = AccountRelayCredentialWritten::try_from((
        paths.relay_assertion.as_path(),
        &device_id,
        "a1.aaaa1111.bbbb2222",
    ))
    .unwrap();
    fixture.app.world_mut().spawn((
        Live,
        Decision {
            value: true,
            details: Details {
                variant: None,
                reason: Reason::Default,
                source: Source::Default,
                snapshot: None,
                context_generation: 0,
                declaration_expiry: None,
                retained_revision: None,
            },
        },
    ));
    let (liveness_tx, liveness_rx) = watch::channel(true);
    let old_credential = DialCredential {
        device_id: device_id.clone(),
        relay_token: Arc::from("a1.aaaa1111.bbbb2222"),
    };
    let old_task = tokio::spawn(async move {
        RemoteStopped(liveness_rx).await;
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
            old_credential,
            AsyncTaskHandle::from(old_task),
        ))
        .id();
    fixture.app.update();
    assert!(fixture.app.world().get_entity(old_dialer).is_ok());

    let _ = AccountRelayCredentialWritten::try_from((
        paths.relay_assertion.as_path(),
        &device_id,
        "a1.cccc3333.dddd4444",
    ))
    .unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    let fresh_token = loop {
        fixture.app.update();
        let world = fixture.app.world_mut();
        let current = world
            .query_filtered::<(Entity, &DialCredential), With<Dialer>>()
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
        time::sleep(Duration::from_millis(5)).await;
    };
    assert_eq!(fresh_token, "a1.cccc3333.dddd4444");
    assert!(fixture.app.world().get_entity(old_dialer).is_err());

    fs::write(paths.state, b"disabled\n").unwrap();
    fixture.app.update();
    fixture.stop().await;
}
