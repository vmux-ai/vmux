use std::env;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tokio::net::UnixListener;
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::time;
use vmux_api::control::{ControlLease, ControlToken};
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_flag::SystemClock;
use vmux_flag::flag::Context;
use vmux_test::TempDir;
use vmux_transport::service::{
    CheckedServiceConnect, ServiceConnectionRecv, ServiceConnectionSend,
};
use vmux_transport::{Executor, Wake};

use super::super::server::{
    Daemon, ExitSignal, ServiceDaemonPlugin, SocketListener, TrustedDesktop,
};
use super::*;

struct Fixture {
    sender: App,
    daemon: App,
    provider: Entity,
    source: Entity,
    socket: PathBuf,
    binary: PathBuf,
    _directory: TempDir,
    exited: mpsc::Receiver<()>,
}

#[cfg(test)]
impl Fixture {
    async fn new() -> Self {
        let directory = TempDir::new("vmux-svc-delivery").unwrap();
        let socket = directory.join("service.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let binary = env::current_exe().unwrap();
        let (wake, _wakes) = mpsc::unbounded_channel();
        let (exit, exited) = mpsc::channel(1);
        let installation = Uuid::new_v4();
        let mut daemon = App::new();
        daemon.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_flag::RuntimePlugin,
            ServiceDaemonPlugin,
        ));
        daemon
            .world_mut()
            .spawn((Name::new("Flag system clock"), SystemClock));
        daemon.world_mut().spawn((
            Daemon,
            SocketListener(Some(listener)),
            ExitSignal(exit),
            Executor(Handle::current()),
            Wake(wake),
            TrustedDesktop::try_from(binary.as_path()).unwrap(),
        ));
        daemon.world_mut().spawn((
            vmux_flag::ProviderBundle::from("development"),
            ReleaseProvider,
            Endpoint::try_from("http://127.0.0.1:9/v1/flags/snapshot").unwrap(),
        ));
        daemon.world_mut().spawn((
            Name::new("Daemon installation"),
            InstallationScope,
            Context::from(installation.to_string().as_str()),
        ));
        daemon.update();
        let mut sender = App::new();
        sender.world_mut().spawn((
            Name::new("Control delivery target"),
            ControlDeliveryTarget::try_from((socket.clone(), binary.as_path())).unwrap(),
        ));
        sender.add_plugins((
            vmux_job::JobsPlugin,
            vmux_flag::RuntimePlugin,
            ControlDeliveryPlugin,
        ));
        let provider = sender
            .world_mut()
            .spawn((
                vmux_flag::ProviderBundle::from("development"),
                ReleaseProvider,
                Endpoint::try_from("http://127.0.0.1:9/v1/flags/snapshot").unwrap(),
            ))
            .id();
        sender.world_mut().spawn((
            Name::new("Sender installation"),
            InstallationScope,
            Context::from(installation.to_string().as_str()),
        ));
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let source = sender
            .world_mut()
            .spawn((
                Name::new("Desktop Control broker credential"),
                Credential::try_from(ControlLease {
                    token: ControlToken::try_from("fixture-delivered-credential".to_string())
                        .unwrap(),
                    account_id: Uuid::new_v4(),
                    device_id: Uuid::new_v4(),
                    workspace_id: Uuid::new_v4(),
                    environment: "development".into(),
                    expires_at: now + 120,
                })
                .unwrap(),
                Revision(1),
            ))
            .id();
        sender
            .world_mut()
            .entity_mut(provider)
            .insert(CredentialSource(source));
        Self {
            sender,
            daemon,
            provider,
            source,
            socket,
            binary,
            _directory: directory,
            exited,
        }
    }

    async fn settle(&mut self, present: bool) {
        let until = Instant::now() + Duration::from_secs(8);
        loop {
            self.sender.update();
            self.daemon.update();
            let world = self.daemon.world_mut();
            let installed = world.query::<&Credential>().iter(world).next().is_some();
            let world = self.sender.world_mut();
            let settled = world
                .query_filtered::<&Delivery, (With<Channel>, Without<Pending>)>()
                .single(world)
                .is_ok_and(|delivery| {
                    delivery.applied == present && (present || delivery.revision > 1)
                });
            if installed == present && settled {
                return;
            }
            assert!(
                Instant::now() < until,
                "production credential delivery did not settle"
            );
            time::sleep(Duration::from_millis(1)).await;
        }
    }

    async fn stop(mut self) {
        self.sender.world_mut().entity_mut(self.provider).despawn();
        self.sender.update();
        let requirement = CodeRequirement::try_from(self.binary.as_path()).unwrap();
        let connection = CheckedServiceConnect {
            path: &self.socket,
            requirement: &requirement,
            uid: unsafe { libc::geteuid() },
        }
        .await
        .unwrap();
        ServiceConnectionSend {
            connection: &connection,
            message: &ClientMessage::Shutdown,
        }
        .await
        .unwrap();
        let result =
            tokio::spawn(async move { ServiceConnectionRecv(&connection).await.unwrap().unwrap() });
        while !result.is_finished() {
            self.daemon.update();
            time::sleep(Duration::from_millis(1)).await;
        }
        assert!(matches!(
            result.await.unwrap(),
            ServiceMessage::ProcessList { .. }
        ));
        self.exited.recv().await.unwrap();
        self.daemon.update();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_desktop_source_reaches_an_independent_signed_daemon_and_unlink_withdraws_it() {
    let mut fixture = Fixture::new().await;
    fixture.settle(true).await;
    let expected = fixture
        .sender
        .world()
        .get::<Credential>(fixture.source)
        .unwrap()
        .as_ref()
        .clone();
    let world = fixture.daemon.world_mut();
    assert_eq!(
        world
            .query::<&Credential>()
            .single(world)
            .unwrap()
            .as_ref()
            .clone(),
        expected
    );
    fixture
        .sender
        .world_mut()
        .entity_mut(fixture.source)
        .remove::<Credential>();
    fixture.settle(false).await;
    fixture.stop().await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn reoffering_after_withdrawal_at_next_revision_applies_without_stale_disconnect() {
    let mut fixture = Fixture::new().await;
    fixture.settle(true).await;
    let initial_nonce = {
        let world = fixture.sender.world_mut();
        world
            .query_filtered::<&Nonce, With<Channel>>()
            .single(world)
            .unwrap()
            .0
    };
    fixture
        .sender
        .world_mut()
        .entity_mut(fixture.source)
        .remove::<Credential>();
    fixture.settle(false).await;

    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let rotated = Credential::try_from(ControlLease {
        token: ControlToken::try_from("fixture-reoffered-credential".to_string()).unwrap(),
        account_id: Uuid::new_v4(),
        device_id: Uuid::new_v4(),
        workspace_id: Uuid::new_v4(),
        environment: "development".into(),
        expires_at: now + 120,
    })
    .unwrap();
    let expected = rotated.as_ref().clone();
    fixture
        .sender
        .world_mut()
        .entity_mut(fixture.source)
        .insert((rotated, Revision(2)));

    let started = Instant::now();
    fixture.settle(true).await;
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "re-offer after withdrawal hit stale disconnect / reconnect backoff: {:?}",
        started.elapsed()
    );
    let after_nonce = {
        let world = fixture.sender.world_mut();
        world
            .query_filtered::<&Nonce, With<Channel>>()
            .single(world)
            .unwrap()
            .0
    };
    assert_eq!(after_nonce, initial_nonce);
    let world = fixture.daemon.world_mut();
    assert_eq!(
        world
            .query::<&Credential>()
            .single(world)
            .unwrap()
            .as_ref()
            .clone(),
        expected
    );
    fixture.stop().await;
}
