use super::*;
use std::env;
use std::mem;
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
use tokio::net::UnixListener;
use tokio::runtime::Handle;
use tokio::sync::mpsc;
use tokio::time;
use vmux_api::control::{
    ControlHello, ControlLease, ControlToken, CredentialOffer, CredentialWithdraw,
};
use vmux_api::protocol::{ClientMessage, ServiceMessage};
use vmux_flag::SystemClock;
use vmux_flag::flag;
use vmux_test::TempDir;
use vmux_transport::Executor;
use vmux_transport::service::{
    CheckedServiceConnect, ServiceConnection, ServiceConnectionRecv, ServiceConnectionSend,
};
use vmux_transport::service_peer::CodeRequirement;

struct Fixture {
    app: bevy_app::App,
    connection: Arc<ServiceConnection>,
    installation: Uuid,
    _directory: TempDir,
    exited: mpsc::Receiver<()>,
}

#[cfg(test)]
impl Fixture {
    async fn new(trusted: bool) -> Self {
        let directory = TempDir::new("vmux-svc-control").unwrap();
        let socket = directory.join("service.sock");
        let listener = UnixListener::bind(&socket).unwrap();
        let binary = env::current_exe().unwrap();
        let policy_binary = if trusted {
            binary.as_path()
        } else {
            Path::new("/bin/ls")
        };
        let (wake, _wakes) = mpsc::unbounded_channel();
        let (exit, exited) = mpsc::channel(1);
        let installation = Uuid::new_v4();
        let mut app = bevy_app::App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_flag::RuntimePlugin,
            super::super::server::ServiceDaemonPlugin,
        ));
        app.world_mut()
            .spawn((Name::new("Flag system clock"), SystemClock));
        app.world_mut().spawn((
            Daemon,
            super::super::server::SocketListener(Some(listener)),
            super::super::server::ExitSignal(exit),
            Executor(Handle::current()),
            Wake(wake),
            TrustedDesktop::try_from(policy_binary).unwrap(),
        ));
        app.world_mut().spawn((
            vmux_flag::ProviderBundle::from("development"),
            ReleaseProvider,
            Endpoint::try_from("http://127.0.0.1:9/v1/flags/snapshot").unwrap(),
        ));
        app.world_mut().spawn((
            Name::new("Control installation"),
            InstallationScope,
            flag::Context::from(installation.to_string().as_str()),
        ));
        app.update();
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
            connection: Arc::new(connection),
            installation,
            _directory: directory,
            exited,
        }
    }

    async fn request(&mut self, message: ClientMessage) -> ServiceMessage {
        ServiceConnectionSend {
            connection: &self.connection,
            message: &message,
        }
        .await
        .unwrap();
        let connection = self.connection.clone();
        let result =
            tokio::spawn(async move { ServiceConnectionRecv(&connection).await.unwrap().unwrap() });
        let until = Instant::now() + Duration::from_secs(5);
        while !result.is_finished() {
            self.app.update();
            assert!(
                Instant::now() < until,
                "production Control request did not complete"
            );
            time::sleep(Duration::from_millis(1)).await;
        }
        result.await.unwrap()
    }

    async fn replace_connection(&mut self) -> Arc<ServiceConnection> {
        let binary = env::current_exe().unwrap();
        let requirement = CodeRequirement::try_from(binary.as_path()).unwrap();
        let socket = self._directory.path().join("service.sock");
        let connection = CheckedServiceConnect {
            path: &socket,
            requirement: &requirement,
            uid: unsafe { libc::geteuid() },
        }
        .await
        .unwrap();
        mem::replace(&mut self.connection, Arc::new(connection))
    }

    fn installed(&mut self) -> Option<ControlLease> {
        let world = self.app.world_mut();
        world
            .query_filtered::<&Credential, With<ControlSource>>()
            .single(world)
            .ok()
            .map(|credential| credential.as_ref().clone())
    }

    async fn stop(mut self) {
        let reply = self.request(ClientMessage::Shutdown).await;
        assert!(matches!(reply, ServiceMessage::ProcessList { .. }));
        self.exited.recv().await.unwrap();
        self.app.update();
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn only_the_actual_signed_desktop_peer_can_install_and_withdraw_a_versioned_credential() {
    for trusted in [true, false] {
        let mut fixture = Fixture::new(trusted).await;
        let hello = ControlHello {
            operation_id: Uuid::new_v4(),
            version: 1,
            installation: fixture.installation,
            environment: "development".into(),
        };
        let ready = match fixture
            .request(ClientMessage::ControlHello(Box::new(hello)))
            .await
        {
            ServiceMessage::ControlReady(ready) => ready,
            other => panic!("unexpected Control hello reply: {other:?}"),
        };
        if !trusted {
            assert_eq!(ready.refusal, Some(CredentialOutcome::Refused));
            assert!(ready.nonce.is_none());
            assert!(fixture.installed().is_none());
            fixture.stop().await;
            continue;
        }
        assert!(ready.refusal.is_none());
        let nonce = ready.nonce.unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs();
        let lease = ControlLease {
            token: ControlToken::try_from("fixture-control-credential".to_string()).unwrap(),
            account_id: Uuid::new_v4(),
            device_id: Uuid::new_v4(),
            workspace_id: Uuid::new_v4(),
            environment: "development".into(),
            expires_at: now + 120,
        };
        let offer = CredentialOffer {
            operation_id: Uuid::new_v4(),
            version: 1,
            nonce,
            installation: fixture.installation,
            source_generation: 1,
            source_revision: 1,
            lease: lease.clone(),
        };
        let installed = match fixture
            .request(ClientMessage::CredentialOffer(Box::new(offer.clone())))
            .await
        {
            ServiceMessage::CredentialReply(reply) => reply,
            other => panic!("unexpected credential offer reply: {other:?}"),
        };
        assert_eq!(installed.outcome, CredentialOutcome::Applied);
        assert_eq!(fixture.installed(), Some(lease.clone()));
        let repeated = match fixture
            .request(ClientMessage::CredentialOffer(Box::new(offer.clone())))
            .await
        {
            ServiceMessage::CredentialReply(reply) => reply,
            other => panic!("unexpected repeated credential reply: {other:?}"),
        };
        assert_eq!(repeated.revision, installed.revision);
        assert_eq!(repeated.outcome, CredentialOutcome::Applied);
        let mut altered = offer.clone();
        altered.lease.token =
            ControlToken::try_from("altered-fixture-credential".to_string()).unwrap();
        let rejected = match fixture
            .request(ClientMessage::CredentialOffer(Box::new(altered)))
            .await
        {
            ServiceMessage::CredentialReply(reply) => reply,
            other => panic!("unexpected altered credential reply: {other:?}"),
        };
        assert_eq!(rejected.outcome, CredentialOutcome::Stale);
        assert_eq!(fixture.installed(), Some(lease));
        let withdrawal = CredentialWithdraw {
            operation_id: Uuid::new_v4(),
            version: 1,
            nonce,
            installation: fixture.installation,
            environment: "development".into(),
            source_generation: 1,
            source_revision: 2,
        };
        let withdrawn = match fixture
            .request(ClientMessage::CredentialWithdraw(Box::new(withdrawal)))
            .await
        {
            ServiceMessage::CredentialReply(reply) => reply,
            other => panic!("unexpected credential withdrawal reply: {other:?}"),
        };
        assert_eq!(withdrawn.outcome, CredentialOutcome::Applied);
        assert!(withdrawn.revision > installed.revision);
        assert!(fixture.installed().is_none());
        fixture.stop().await;
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn connection_replacement_and_invalid_contexts_cannot_reuse_an_old_credential_offer() {
    let mut fixture = Fixture::new(true).await;
    let mut hello = ControlHello {
        operation_id: Uuid::new_v4(),
        version: 0,
        installation: fixture.installation,
        environment: "development".into(),
    };
    let unsupported = fixture
        .request(ClientMessage::ControlHello(Box::new(hello.clone())))
        .await;
    assert!(matches!(
        unsupported,
        ServiceMessage::ControlReady(ControlReady {
            refusal: Some(CredentialOutcome::Unsupported),
            ..
        })
    ));
    hello.version = 1;
    hello.operation_id = Uuid::new_v4();
    let nonce = match fixture
        .request(ClientMessage::ControlHello(Box::new(hello.clone())))
        .await
    {
        ServiceMessage::ControlReady(ready) => ready.nonce.unwrap(),
        other => panic!("unexpected Control hello: {other:?}"),
    };
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let offer = CredentialOffer {
        operation_id: Uuid::new_v4(),
        version: 1,
        nonce,
        installation: fixture.installation,
        source_generation: 1,
        source_revision: 1,
        lease: ControlLease {
            token: ControlToken::try_from("context-fixture-credential".to_string()).unwrap(),
            account_id: Uuid::new_v4(),
            device_id: Uuid::new_v4(),
            workspace_id: Uuid::new_v4(),
            environment: "development".into(),
            expires_at: now + 120,
        },
    };
    for case in 0..4 {
        let mut invalid = offer.clone();
        let expected = match case {
            0 => {
                invalid.nonce = Uuid::new_v4();
                CredentialOutcome::Stale
            }
            1 => {
                invalid.installation = Uuid::new_v4();
                CredentialOutcome::Invalid
            }
            2 => {
                invalid.lease.environment = "production".into();
                CredentialOutcome::Invalid
            }
            _ => {
                invalid.lease.expires_at = now - 1;
                CredentialOutcome::Expired
            }
        };
        let reply = fixture
            .request(ClientMessage::CredentialOffer(Box::new(invalid)))
            .await;
        assert!(
            matches!(reply, ServiceMessage::CredentialReply(reply) if reply.outcome == expected)
        );
        assert!(fixture.installed().is_none());
    }
    let accepted = fixture
        .request(ClientMessage::CredentialOffer(Box::new(offer.clone())))
        .await;
    assert!(
        matches!(accepted, ServiceMessage::CredentialReply(reply) if reply.outcome == CredentialOutcome::Applied)
    );
    let old = fixture.replace_connection().await;
    hello.operation_id = Uuid::new_v4();
    let next_nonce = match fixture
        .request(ClientMessage::ControlHello(Box::new(hello)))
        .await
    {
        ServiceMessage::ControlReady(ready) => ready.nonce.unwrap(),
        other => panic!("unexpected replacement hello: {other:?}"),
    };
    assert_ne!(nonce, next_nonce);
    let replacement = mem::replace(&mut fixture.connection, old);
    let mut stale = offer.clone();
    stale.operation_id = Uuid::new_v4();
    stale.source_revision = 2;
    let rejected = fixture
        .request(ClientMessage::CredentialOffer(Box::new(stale)))
        .await;
    assert!(
        matches!(rejected, ServiceMessage::CredentialReply(reply) if reply.outcome == CredentialOutcome::Stale)
    );
    assert_eq!(fixture.installed(), Some(offer.lease.clone()));
    fixture.connection = replacement;
    let mut fresh = offer;
    fresh.operation_id = Uuid::new_v4();
    fresh.nonce = next_nonce;
    fresh.lease.token =
        ControlToken::try_from("replacement-fixture-credential".to_string()).unwrap();
    let expected = fresh.lease.clone();
    let replaced = fixture
        .request(ClientMessage::CredentialOffer(Box::new(fresh)))
        .await;
    assert!(
        matches!(replaced, ServiceMessage::CredentialReply(reply) if reply.outcome == CredentialOutcome::Applied)
    );
    assert_eq!(fixture.installed(), Some(expected));
    fixture.stop().await;
}
