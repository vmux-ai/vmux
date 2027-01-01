use std::io::{BufRead, BufReader, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, mpsc};
use std::task::Wake;
use std::thread;
use std::time::Duration;

use super::*;
use bevy_tasks::{IoTaskPool, TaskPoolBuilder, futures_lite::future};
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget};
use vmux_profile::mcp_credentials::{
    McpCredentialAccess, McpCredentialRevisionCheck, McpCredentialStableRevision,
    McpCredentialStorage, McpCredentialTransactionFuture, McpCredentialsLoaded,
};
use vmux_tool::io::ObservationIoPlugin;

#[test]
fn pkce_challenge_matches_the_rfc7636_example_without_base64_padding() {
    let verifier = crate::oauth::PkceVerifier("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk".into());
    assert_eq!(
        crate::oauth::PkceChallenge::from(&verifier).0,
        "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
    );
}

#[test]
fn ui_oauth_discovery_falls_back_to_root_well_known_endpoints() {
    IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let base = format!("http://127.0.0.1:{port}");
    let server_base = base.clone();
    let server_thread = thread::spawn(move || {
        for _ in 0..4 {
            let (mut stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(&mut stream);
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            let path = line.split_whitespace().nth(1).unwrap_or_default();
            let (status, body) = match path {
                "/.well-known/oauth-protected-resource" => (
                    "200 OK",
                    format!(r#"{{"authorization_servers":["{server_base}/tenant"]}}"#),
                ),
                "/.well-known/oauth-authorization-server" => (
                    "200 OK",
                    format!(
                        r#"{{"authorization_endpoint":"{server_base}/authorize","token_endpoint":"{server_base}/token","registration_endpoint":null}}"#
                    ),
                ),
                _ => ("404 Not Found", "not found".to_string()),
            };
            let response = format!(
                "HTTP/1.1 {status}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            stream.write_all(response.as_bytes()).unwrap();
        }
    });

    let mut client = crate::oauth::OauthClient::try_from(()).unwrap();
    client.allow_loopback_http = true;
    let http = Http(client);
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::super::McpConnectionPlugin,
    ));
    let owner = app.world_mut().spawn_empty().id();
    let server = app
        .world_mut()
        .spawn(McpCatalogServer {
            id: "linear".into(),
            url: format!("{base}/mcp"),
            scopes: Vec::new(),
            ..Default::default()
        })
        .id();
    let operation = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("mcp.connect").unwrap().running(),
            OperationRetained,
            EntityTarget::<McpCatalogServer>::new(server),
            super::super::McpConnectionOperation,
            Active,
            PhaseState(Phase::Protected),
            Source {
                generation: 1,
                id: "linear".into(),
                owner,
                disconnect: false,
            },
            McpCatalogServer {
                id: "linear".into(),
                url: format!("{base}/mcp"),
                scopes: Vec::new(),
                ..Default::default()
            },
            http,
            crate::oauth::OauthCallback::try_from(()).unwrap(),
        ))
        .id();

    let deadline = Instant::now() + Duration::from_secs(5);
    while app.world().get::<AuthorizationServer>(operation).is_none() {
        app.update();
        assert!(
            Instant::now() < deadline,
            "UI OAuth discovery did not finish"
        );
        thread::sleep(Duration::from_millis(5));
    }
    let discovered = app.world().get::<AuthorizationServer>(operation).unwrap();
    assert_eq!(
        discovered.authorization_endpoint,
        format!("{base}/authorize")
    );
    assert_eq!(discovered.token_endpoint, format!("{base}/token"));
    server_thread.join().unwrap();
}

struct CompletionWake(mpsc::Sender<()>);

impl CompletionWake {
    fn install(self, app: &mut App) {
        app.insert_resource(vmux_ecs::JobWake(Arc::new(self).into()));
    }
}

impl Wake for CompletionWake {
    fn wake(self: Arc<Self>) {
        let _ = self.0.send(());
    }
}

#[test]
fn pending_io_wakes_the_reactive_host_before_the_next_input() {
    IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
    let (notify, notified) = mpsc::channel();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::super::McpConnectionPlugin,
    ));
    CompletionWake(notify).install(&mut app);
    let (release, wait) = mpsc::channel();
    let operation = app
        .world_mut()
        .spawn(AsyncIoTask::spawn(async move {
            wait.recv().unwrap();
            Ok::<_, String>(CredentialWritten)
        }))
        .id();
    notified
        .recv_timeout(Duration::from_secs(3))
        .expect("registered IO did not wake the idle host");
    app.update();
    assert!(notified.try_recv().is_err());
    release.send(()).unwrap();
    notified
        .recv_timeout(Duration::from_secs(3))
        .expect("completed IO did not wake the idle host");
    app.update();
    assert!(app.world().get::<CredentialWritten>(operation).is_some());
    assert!(
        app.world()
            .get::<AsyncIoTask<CredentialWritten>>(operation)
            .is_none()
    );
}

#[test]
fn profile_removal_refuses_pending_connect_and_disconnect_and_releases_claims() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::super::McpConnectionPlugin,
    ));
    for disconnect in [false, true] {
        let owner = app.world_mut().spawn_empty().id();
        let page = app
            .world_mut()
            .spawn(super::super::McpPageState {
                pending: true,
                owner: Some(owner),
                ..Default::default()
            })
            .id();
        let server = app
            .world_mut()
            .spawn(McpCatalogServer {
                id: "linear".into(),
                url: "https://mcp.linear.app/mcp".into(),
                scopes: Vec::new(),
                ..Default::default()
            })
            .id();
        let operation = app
            .world_mut()
            .spawn((
                OperationBundle::try_new(if disconnect {
                    "mcp.disconnect"
                } else {
                    "mcp.connect"
                })
                .unwrap()
                .running(),
                OperationRetained,
                OperationTarget::new(page),
                EntityTarget::<McpCatalogServer>::new(server),
                super::super::McpConnectionOperation,
                PendingMcpOperation {
                    generation: 1,
                    owner,
                    id: "linear".into(),
                    disconnect,
                },
            ))
            .id();
        app.world_mut().entity_mut(page).insert(
            EntityTarget::<super::super::McpConnectionOperation>::new(operation),
        );
        app.world_mut()
            .entity_mut(server)
            .insert(super::super::McpServerClaim {
                operation: Some(operation),
            });
        app.world_mut().despawn(owner);
        app.update();
        assert_eq!(
            app.world().get::<OperationState>(operation),
            Some(&OperationState::Failed)
        );
        assert!(app.world().get::<OperationRetained>(operation).is_none());
        assert!(app.world().get::<PendingMcpOperation>(operation).is_none());
        assert_eq!(
            app.world()
                .get::<super::super::McpServerClaim>(server)
                .unwrap()
                .operation,
            None
        );
        let state = app.world().get::<super::super::McpPageState>(page).unwrap();
        assert!(!state.pending && !state.loading);
        let result = app.world().get::<McpCompletion>(page).unwrap();
        assert!(!result.success);
        assert_eq!(result.disconnect, disconnect);
    }
}

#[test]
fn retained_credentials_do_not_replace_the_profile_during_commit() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::super::McpConnectionPlugin,
    ));
    let credentials = McpCredentials {
        access: McpCredentialAccess::default(),
        storage: McpCredentialStorage::from((
            vmux_profile::Profile::named("native-commit-contract"),
            vmux_profile::Paths::current(),
        )),
    };
    let owner = app.world_mut().spawn(credentials.clone()).id();
    let server = McpCatalogServer {
        id: "linear".into(),
        url: "https://mcp.linear.app/mcp".into(),
        scopes: Vec::new(),
        ..Default::default()
    };
    let catalog = app.world_mut().spawn(server.clone()).id();
    let directory = tempfile::tempdir().unwrap();
    let operation = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("mcp.connect").unwrap().running(),
            OperationRetained,
            EntityTarget::<McpCatalogServer>::new(catalog),
            super::super::McpConnectionOperation,
            Active,
            PhaseState(Phase::Prepare),
            Source {
                generation: 1,
                id: "linear".into(),
                owner,
                disconnect: false,
            },
            Credentials(credentials),
            server,
            Store::from((
                directory.path().join("config"),
                directory.path().join("home"),
            )),
            OriginalManifest(Some(crate::mcp_config::ConfigFile::default())),
            AuthorizationServer {
                authorization_endpoint: "https://auth.example/authorize".into(),
                token_endpoint: "https://auth.example/token".into(),
                registration_endpoint: None,
                ..Default::default()
            },
            ClientRegistration {
                client_id: "fixture-client".into(),
                client_secret: None,
            },
            TokenResponse {
                access_token: "fixture-token".into(),
                refresh_token: None,
                expires_in: None,
                scope: None,
            },
            (CredentialWritten, crate::mcp_config::McpConfigWritten),
        ))
        .id();
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Succeeded)
    );
    assert!(app.world().get::<McpCredentials>(owner).is_some());
    assert!(app.world().get::<Credentials>(operation).is_none());
    assert!(!directory.path().join("config").exists());
}

#[test]
fn callback_denial_after_an_empty_poll_retires_authentication_without_exchange() {
    IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
    let listener = crate::oauth::OauthCallback::try_from(()).unwrap();
    let address = listener
        .redirect
        .strip_prefix("http://")
        .unwrap()
        .strip_suffix("/callback")
        .unwrap()
        .to_string();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::super::McpConnectionPlugin,
    ));
    let owner = app.world_mut().spawn_empty().id();
    let server = app
        .world_mut()
        .spawn(McpCatalogServer {
            id: "linear".into(),
            url: "https://mcp.linear.app/mcp".into(),
            scopes: Vec::new(),
            ..Default::default()
        })
        .id();
    let operation = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("mcp.connect").unwrap().running(),
            OperationRetained,
            EntityTarget::<McpCatalogServer>::new(server),
            super::super::McpConnectionOperation,
            Active,
            PhaseState(Phase::Callback),
            Source {
                generation: 1,
                id: "linear".into(),
                owner,
                disconnect: false,
            },
            listener,
            Pkce {
                verifier: "unused".into(),
                deadline: Instant::now() + Duration::from_secs(3),
            },
            CallbackState("expected".into()),
            Code(None),
        ))
        .id();
    app.update();
    let sender = thread::spawn(move || {
        let mut stream = TcpStream::connect(address).unwrap();
        stream
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        stream
            .write_all(b"GET /callback?state=expected&error=access_denied HTTP/1.1\r\n\r\n")
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        response
    });
    let deadline = Instant::now() + Duration::from_secs(3);
    while app.world().get::<Active>(operation).is_some() {
        app.update();
        assert!(Instant::now() < deadline, "OAuth denial did not drain");
        thread::sleep(Duration::from_millis(5));
    }
    assert!(sender.join().unwrap().starts_with("HTTP/1.1 400"));
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
    assert!(
        app.world()
            .get::<AsyncIoTask<TokenResponse>>(operation)
            .is_none()
    );
    assert!(app.world().get::<CallbackListener>(operation).is_none());
}

#[test]
fn accepted_io_retains_credential_lease_after_page_removal_until_completion() {
    IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
    let access = McpCredentialAccess::default();
    let before = McpCredentialStableRevision::try_from(&access).unwrap().0;
    let transaction = future::block_on(McpCredentialTransactionFuture::from(&access)).unwrap();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::super::McpConnectionPlugin,
    ));
    let owner = app.world_mut().spawn_empty().id();
    let page = app
        .world_mut()
        .spawn(super::super::McpPageState::default())
        .id();
    let server = app
        .world_mut()
        .spawn(McpCatalogServer {
            id: "linear".into(),
            url: "https://mcp.linear.app/mcp".into(),
            scopes: Vec::new(),
            ..Default::default()
        })
        .id();
    let (release, wait) = mpsc::channel();
    let operation = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("mcp.connect").unwrap().running(),
            OperationRetained,
            OperationTarget::new(page),
            EntityTarget::<McpCatalogServer>::new(server),
            super::super::McpConnectionOperation,
            Active,
            PhaseState(Phase::Complete),
            Source {
                generation: 1,
                id: "linear".into(),
                owner,
                disconnect: false,
            },
            CredentialLease {
                _lease: transaction,
            },
            AsyncIoTask::spawn(async move {
                wait.recv().unwrap();
                Ok::<_, String>(CredentialWritten)
            }),
        ))
        .id();
    app.world_mut()
        .entity_mut(server)
        .insert(super::super::McpServerClaim {
            operation: Some(operation),
        });
    app.world_mut().despawn(page);
    for _ in 0..3 {
        app.update();
    }
    assert!(app.world().get::<CredentialLease>(operation).is_some());
    assert!(app.world().get::<OperationRetained>(operation).is_some());
    assert!(
        app.world()
            .get::<AsyncIoTask<CredentialWritten>>(operation)
            .is_some()
    );
    assert_eq!(
        McpCredentialRevisionCheck::try_from((&access, before, || "stale"))
            .unwrap()
            .0,
        None
    );
    release.send(()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while app.world().get::<Active>(operation).is_some() {
        app.update();
        assert!(
            Instant::now() < deadline,
            "credential lease or accepted IO did not retire"
        );
        thread::sleep(Duration::from_millis(5));
    }
    assert!(app.world().get::<CredentialLease>(operation).is_none());
    assert!(app.world().get::<OperationRetained>(operation).is_none());
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Succeeded)
    );
    let after = McpCredentialStableRevision::try_from(&access).unwrap().0;
    assert!(after > before);
    assert_eq!(
        McpCredentialRevisionCheck::try_from((&access, after, || "current"))
            .unwrap()
            .0,
        Some("current")
    );
}

#[test]
fn missing_native_issuer_refuses_authentication_before_http_registration() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::super::McpConnectionPlugin,
    ));
    let owner = app.world_mut().spawn_empty().id();
    let server = app
        .world_mut()
        .spawn(McpCatalogServer {
            id: "linear".into(),
            url: "https://mcp.linear.app/mcp".into(),
            scopes: Vec::new(),
            ..Default::default()
        })
        .id();
    let operation = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("mcp.connect").unwrap().running(),
            OperationRetained,
            EntityTarget::<McpCatalogServer>::new(server),
            super::super::McpConnectionOperation,
            Source {
                generation: 1,
                id: "linear".into(),
                owner,
                disconnect: false,
            },
            Active,
            PhaseState(Phase::Authorization),
            Http(crate::oauth::OauthClient::try_from(()).unwrap()),
            ProtectedResource {
                authorization_servers: Vec::new(),
            },
        ))
        .id();
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
    assert!(
        app.world()
            .get::<AsyncIoTask<AuthorizationServer>>(operation)
            .is_none()
    );
    assert!(
        app.world()
            .get::<AsyncIoTask<ClientRegistration>>(operation)
            .is_none()
    );
}
#[test]
fn failed_manifest_write_restores_the_original_before_releasing_the_transaction() {
    IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
    let directory = tempfile::tempdir().unwrap();
    let store = Store::from((
        directory.path().join("config"),
        directory.path().join("home"),
    ));
    let mut original = crate::mcp_config::ConfigFile::default();
    original.servers.insert(
        "preserved".into(),
        crate::mcp_config::ServerOverride::Define(crate::mcp_config::ServerSpec::Http {
            url: "https://preserved.example/mcp".into(),
            headers: Default::default(),
            header_env: Default::default(),
            bearer_token_env_var: None,
            auth: crate::mcp_config::AuthSpec::None,
            enabled: true,
            agents: Vec::new(),
            disclosure: crate::Disclosure::Compact,
        }),
    );
    crate::mcp_config::McpConfigStore::from(store.paths.config_dir.as_path())
        .write(&original)
        .unwrap();
    let access = McpCredentialAccess::default();
    let transaction = future::block_on(McpCredentialTransactionFuture::from(&access)).unwrap();
    let store_lease = future::block_on(vmux_tool::LeaseAcquire::from(&store.execution));
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::super::McpConnectionPlugin,
    ));
    let profile = vmux_profile::Profile::named("native-auth-contract");
    let credentials = McpCredentials {
        access: access.clone(),
        storage: McpCredentialStorage::from((profile, vmux_profile::Paths::current())),
    };
    let owner = app.world_mut().spawn_empty().id();
    let server = app
        .world_mut()
        .spawn(McpCatalogServer {
            id: "linear".into(),
            url: "https://mcp.linear.app/mcp".into(),
            scopes: Vec::new(),
            ..Default::default()
        })
        .id();
    let operation = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("mcp.connect").unwrap().running(),
            OperationRetained,
            EntityTarget::<McpCatalogServer>::new(server),
            super::super::McpConnectionOperation,
            Active,
            Source {
                generation: 1,
                id: "linear".into(),
                owner,
                disconnect: false,
            },
            PhaseState(Phase::ManifestRollback),
            PrimaryFailure("mock partial config write".into()),
            store.clone(),
            Credentials(credentials),
            OriginalManifest(Some(original.clone())),
            OriginalCredential(None),
            StoreLease {
                _lease: store_lease,
            },
            CredentialLease {
                _lease: transaction,
            },
            CredentialRestored,
        ))
        .id();
    let mut partial = original.clone();
    partial.servers.insert(
        "linear".into(),
        crate::mcp_config::ServerOverride::Define(crate::mcp_config::ServerSpec::Http {
            url: "https://mcp.linear.app/mcp".into(),
            headers: Default::default(),
            header_env: Default::default(),
            bearer_token_env_var: None,
            auth: crate::mcp_config::AuthSpec::None,
            enabled: true,
            agents: Vec::new(),
            disclosure: crate::Disclosure::Compact,
        }),
    );
    crate::mcp_config::McpConfigStore::from(store.paths.config_dir.as_path())
        .write(&partial)
        .unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while app.world().get::<Active>(operation).is_some() {
        app.update();
        assert!(Instant::now() < deadline, "manifest rollback did not drain");
        thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        crate::ConfigFile::try_from(&crate::mcp_config::McpConfigStore::from(
            store.paths.config_dir.as_path(),
        ))
        .unwrap()
        .servers,
        original.servers
    );
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
    assert!(app.world().get::<CredentialLease>(operation).is_none());
    assert!(app.world().get::<StoreLease>(operation).is_none());
    assert!(
        McpCredentialStableRevision::try_from(&access)
            .unwrap()
            .0
            .is_multiple_of(2)
    );
}

#[test]
fn cancellation_during_acquire_completes_without_writing_credentials() {
    IoTaskPool::get_or_init(|| TaskPoolBuilder::new().num_threads(2).build());
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::super::McpConnectionPlugin,
    ));
    let temp = tempfile::tempdir().unwrap();
    let store = Store::from((temp.path().join("config"), temp.path().join("home")));
    let access = McpCredentialAccess::default();
    let profile = vmux_profile::Profile::named("cancel-acquire-contract");
    let credentials = McpCredentials {
        access: access.clone(),
        storage: McpCredentialStorage::from((
            profile.clone(),
            vmux_profile::Paths::at(profile, temp.path().join("profiles")),
        )),
    };
    let owner = app.world_mut().spawn(credentials.clone()).id();
    let server = app
        .world_mut()
        .spawn(McpCatalogServer {
            id: "linear".into(),
            url: "https://mcp.linear.app/mcp".into(),
            scopes: Vec::new(),
            ..Default::default()
        })
        .id();
    let cancelled = Arc::new(AtomicBool::new(true));
    let operation = app
        .world_mut()
        .spawn((
            OperationBundle::try_new("mcp.connect").unwrap().running(),
            OperationRetained,
            EntityTarget::<McpCatalogServer>::new(server),
            super::super::McpConnectionOperation,
            Active,
            Cancellation(cancelled),
            Source {
                generation: 1,
                id: "linear".into(),
                owner,
                disconnect: false,
            },
            PhaseState(Phase::Prepare),
            McpCatalogServer {
                id: "linear".into(),
                url: "https://mcp.linear.app/mcp".into(),
                scopes: Vec::new(),
                ..Default::default()
            },
            store,
            Credentials(credentials.clone()),
            OriginalManifest(Some(crate::mcp_config::ConfigFile::default())),
            AuthorizationServer {
                authorization_endpoint: "https://auth.example/authorize".into(),
                token_endpoint: "https://auth.example/token".into(),
                registration_endpoint: None,
                device_authorization_endpoint: None,
            },
            ClientRegistration {
                client_id: "cid".into(),
                client_secret: None,
            },
            TokenResponse {
                access_token: "secret".into(),
                refresh_token: None,
                expires_in: None,
                scope: None,
            },
        ))
        .id();
    app.update();
    app.update();
    assert_eq!(
        app.world().get::<OperationState>(operation),
        Some(&OperationState::Failed)
    );
    assert!(
        McpCredentialsLoaded::try_from((&credentials.storage, "linear"))
            .unwrap()
            .0
            .is_none()
    );
}
