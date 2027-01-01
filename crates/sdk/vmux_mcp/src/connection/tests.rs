use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use vmux_manifest::manifest::FeatureManifest;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::mcp::{
    ConnectorSetupRoute, McpAuthorization, McpLinkOpenRequest, McpServerCancelRequest,
    McpServerRequest,
};
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{EntityTarget, OperationTarget, UiEvent, UiPageReady};
use vmux_profile::mcp_credentials::{McpCredentialAccess, McpCredentialStorage};
use vmux_tool::io::ObservationIoPlugin;

use super::links::ExternalLink;
use super::{
    Cancellation, ConnectorConnectionCompleted, McpAuthorizationUrl, McpConnectionOperation,
    McpPageState, OperationCancelGuard, PendingMcpOperation,
};
use crate::oauth::{
    CancelledWait, DevicePollOutcomeStep, DeviceToken, OauthCallbackTarget, OauthClient,
    OauthEndpointUrl, OauthWellKnownUrl,
};

#[test]
fn connector_links_open_in_app_and_queue_external_opening_only_on_request() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::McpConnectionPlugin,
    ));
    let manifest: &'static FeatureManifest = crate::Feature::MANIFEST.into();
    app.world_mut().spawn(manifest.clone());
    app.update();
    let url = "https://github.com/login/device";
    let target = app
        .world_mut()
        .spawn(McpPageState {
            generation: 1,
            pending: true,
            authorization: Some(McpAuthorization {
                url: url.into(),
                code: Some("ABCD-1234".into()),
            }),
            ..Default::default()
        })
        .id();
    app.world_mut().trigger(UiEvent {
        page: target,
        payload: McpLinkOpenRequest {
            url: url.into(),
            external: false,
        },
    });
    app.world_mut().flush();
    let opens = app
        .world_mut()
        .resource_mut::<Messages<vmux_manifest::BrowserOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(opens.len(), 1);
    assert!(opens[0].source == target && opens[0].url == url);
    app.world_mut().trigger(UiEvent {
        page: target,
        payload: McpLinkOpenRequest {
            url: url.into(),
            external: true,
        },
    });
    app.world_mut().flush();
    let mut links = app.world_mut().query::<(&ExternalLink, &ChildOf)>();
    let requested = links.iter(app.world()).collect::<Vec<_>>();
    assert_eq!(requested.len(), 1);
    assert_eq!(requested[0].0.0, url);
    assert_eq!(requested[0].1.parent(), target);
    assert!(
        app.world()
            .resource::<Messages<super::PageOpenRequest>>()
            .is_empty()
    );
}

#[test]
fn connector_links_reject_unpublished_urls_and_non_https_schemes() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::McpConnectionPlugin,
    ));
    let target = app.world_mut().spawn(McpPageState::default()).id();
    for url in [
        "https://example.com",
        "file:///tmp/private",
        "javascript:alert(1)",
    ] {
        app.world_mut().trigger(UiEvent {
            page: target,
            payload: McpLinkOpenRequest {
                url: url.into(),
                external: false,
            },
        });
    }
    app.world_mut().flush();
    assert!(
        app.world()
            .resource::<Messages<super::PageOpenRequest>>()
            .is_empty()
    );
    let mut links = app.world_mut().query::<&ExternalLink>();
    assert_eq!(links.iter(app.world()).count(), 0);
}

#[test]
fn sign_in_progress_opens_from_its_setup_page_and_keeps_the_verification_code() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::McpConnectionPlugin,
    ));
    let authorization = McpAuthorization {
        url: "https://github.com/login/device".into(),
        code: Some("ABCD-1234".into()),
    };
    let target = app
        .world_mut()
        .spawn((
            McpPageState {
                generation: 1,
                pending: true,
                ..Default::default()
            },
            vmux_ecs::UiIpcReady,
        ))
        .id();
    let operation = app
        .world_mut()
        .spawn((
            McpConnectionOperation,
            OperationTarget::new(target),
            McpAuthorizationUrl {
                generation: 1,
                authorization: authorization.clone(),
            },
        ))
        .id();
    app.world_mut()
        .entity_mut(target)
        .insert(EntityTarget::<McpConnectionOperation>::new(operation));
    app.update();
    let opens = app
        .world_mut()
        .resource_mut::<Messages<vmux_manifest::BrowserOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(opens.len(), 1);
    assert!(opens[0].source == target && opens[0].url == authorization.url);
    assert_eq!(
        app.world()
            .get::<McpPageState>(target)
            .unwrap()
            .authorization,
        Some(authorization)
    );
}

#[test]
fn leaving_a_setup_page_cancels_polling_without_removing_its_account() {
    for destination in [
        "vmux://tools/connectors",
        "vmux://tools/connectors/linear/setup",
        "vmux://start/",
    ] {
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            ObservationIoPlugin,
            crate::McpRegistryPlugin,
            super::McpConnectionPlugin,
        ));
        let cancellation = Cancellation::default();
        let owner = app.world_mut().spawn_empty().id();
        let target = app
            .world_mut()
            .spawn((
                super::SetupOwner(ConnectorSetupRoute("github".into())),
                vmux_ecs::PageMetadata {
                    url: destination.into(),
                    ..Default::default()
                },
                McpPageState {
                    generation: 1,
                    owner: Some(owner),
                    loaded: true,
                    pending: true,
                    ..Default::default()
                },
            ))
            .id();
        let operation = app
            .world_mut()
            .spawn((
                McpConnectionOperation,
                OperationTarget::new(target),
                cancellation.clone(),
                PendingMcpOperation {
                    generation: 1,
                    owner,
                    id: "github".into(),
                    disconnect: false,
                },
            ))
            .id();
        app.world_mut()
            .entity_mut(target)
            .insert(EntityTarget::<McpConnectionOperation>::new(operation));
        app.world_mut().trigger(UiPageReady { page: target });
        app.world_mut().flush();
        assert!(cancellation.0.load(Ordering::Acquire));
        let state = app.world().get::<McpPageState>(target).unwrap();
        assert!(!state.pending && state.authorization.is_none());
    }
}

#[test]
fn closing_setup_reports_cancellation_even_before_sign_in_starts() {
    for running in [false, true] {
        let recorded = Arc::new(Mutex::new(Vec::new()));
        let received = recorded.clone();
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            ObservationIoPlugin,
            crate::McpRegistryPlugin,
            super::McpConnectionPlugin,
        ))
        .add_observer(move |event: On<ConnectorConnectionCompleted>| {
            received.lock().unwrap().push(event.event().0.clone());
        });
        let cancellation = Cancellation::default();
        let owner = app
            .world_mut()
            .spawn((
                super::SetupOwner(ConnectorSetupRoute("github".into())),
                McpPageState::default(),
            ))
            .id();
        if running {
            let operation = app
                .world_mut()
                .spawn((McpConnectionOperation, cancellation.clone()))
                .id();
            app.world_mut()
                .entity_mut(owner)
                .insert(EntityTarget::<McpConnectionOperation>::new(operation));
        }
        app.world_mut().entity_mut(owner).despawn();
        app.world_mut().flush();
        let outcomes = recorded.lock().unwrap();
        assert_eq!(outcomes.len(), 1);
        assert_eq!(outcomes[0].id, "github");
        assert!(!outcomes[0].success);
        assert_eq!(cancellation.0.load(Ordering::Acquire), running);
    }
}

#[test]
fn disposing_an_authentication_operation_cancels_its_polling() {
    let cancellation = Cancellation::default();
    let mut app = App::new();
    let entity = app
        .world_mut()
        .spawn(OperationCancelGuard(Arc::clone(&cancellation.0)))
        .id();
    app.world_mut().despawn(entity);
    assert!(cancellation.0.load(Ordering::Acquire));
}

#[test]
fn device_authorization_waits_slows_down_and_stops_on_denial_or_expiry() {
    let mut interval = 5;
    for error in ["authorization_pending", "slow_down"] {
        let response: DeviceToken =
            serde_json::from_value(serde_json::json!({"error": error})).unwrap();
        let step = DevicePollOutcomeStep::try_from((response, interval)).unwrap();
        interval = step.next_interval;
        assert!(step.token.is_none());
    }
    assert_eq!(interval, 10);
    for (error, message) in [
        ("access_denied", "Authentication was denied"),
        ("expired_token", "Authentication timed out"),
    ] {
        let response: DeviceToken =
            serde_json::from_value(serde_json::json!({"error": error})).unwrap();
        assert_eq!(
            DevicePollOutcomeStep::try_from((response, interval))
                .err()
                .as_deref(),
            Some(message)
        );
    }
    let response: DeviceToken = serde_json::from_value(
        serde_json::json!({"access_token": "approved", "expires_in": 28800}),
    )
    .unwrap();
    let token = DevicePollOutcomeStep::try_from((response, interval))
        .unwrap()
        .token
        .unwrap();
    assert_eq!(token.access_token, "approved");
    assert_eq!(token.expires_in, Some(28800));
}

#[test]
fn cancelling_device_sign_in_interrupts_the_polling_wait() {
    let cancellation = Cancellation::default();
    cancellation.0.store(true, Ordering::Release);
    let started = Instant::now();
    assert!(
        crate::oauth::CancelledWaitDone::try_from((
            CancelledWait {
                duration: Duration::from_secs(30),
            },
            cancellation.0.as_ref(),
        ))
        .is_err()
    );
    assert!(started.elapsed() < Duration::from_secs(1));
}

#[test]
fn snapshot_requests_are_retained_before_the_browser_is_ready() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::McpConnectionPlugin,
    ));
    let target = app.world_mut().spawn_empty().id();
    app.world_mut()
        .trigger(super::McpSnapshotRequest { target });
    app.world_mut().flush();
    assert!(app.world().get::<McpPageState>(target).unwrap().loading);
    assert!(
        app.world()
            .get::<super::PendingMcpSnapshot>(target)
            .is_some()
    );
}

#[test]
fn only_connector_pages_load_account_connections_on_page_ready() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::McpConnectionPlugin,
    ));
    for (url, should_load) in [
        ("vmux://tools/connectors", true),
        ("vmux://connectors/", true),
        ("vmux://tools/mcp", false),
        ("vmux://tools/acp", false),
    ] {
        let target = app
            .world_mut()
            .spawn(vmux_ecs::PageMetadata {
                url: url.into(),
                ..Default::default()
            })
            .id();
        app.world_mut().trigger(UiPageReady { page: target });
        app.update();
        assert_eq!(
            app.world().get::<McpPageState>(target).is_some(),
            should_load,
            "{url}"
        );
    }
}

#[test]
fn oauth_callback_requires_the_matching_state() {
    assert_eq!(
        crate::oauth_callback::OauthCallbackCode::try_from((
            OauthCallbackTarget("/callback?code=abc&state=expected"),
            "expected"
        ))
        .unwrap()
        .0,
        "abc"
    );
    assert!(
        crate::oauth_callback::OauthCallbackCode::try_from((
            OauthCallbackTarget("/callback?code=abc&state=wrong"),
            "expected"
        ))
        .is_err()
    );
}

#[test]
fn oauth_endpoints_require_https() {
    let client = OauthClient::try_from(()).unwrap();
    assert!(OauthEndpointUrl::try_from((&client, "http://example.com", "endpoint")).is_err());
    assert!(OauthEndpointUrl::try_from((&client, "https://example.com", "endpoint")).is_ok());
}

#[test]
fn authorization_metadata_preserves_the_issuer_path() {
    let client = OauthClient::try_from(()).unwrap();
    assert_eq!(
        OauthWellKnownUrl::try_from((
            &client,
            "https://auth.example.com/tenant",
            "issuer",
            "oauth-authorization-server",
            true,
        ))
        .unwrap()
        .0
        .as_str(),
        "https://auth.example.com/.well-known/oauth-authorization-server/tenant"
    );
}

#[test]
fn admission_uses_shared_server_facts_and_refuses_foreign_or_unreadable_slots() {
    for (occupied, owned, authenticated, readable, expected) in [
        (false, false, false, true, Some(false)),
        (true, true, true, true, Some(true)),
        (true, true, false, true, Some(false)),
        (true, false, false, true, None),
        (true, true, true, false, None),
    ] {
        let mut app = App::new();
        app.add_plugins((
            TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            ObservationIoPlugin,
            crate::McpRegistryPlugin,
            super::McpConnectionPlugin,
        ));
        let directory = tempfile::tempdir().unwrap();
        let profile = vmux_profile::Profile::from("admission-contract");
        let owner = app
            .world_mut()
            .spawn(vmux_profile::McpCredentials {
                access: McpCredentialAccess::default(),
                storage: McpCredentialStorage::from((
                    profile.clone(),
                    vmux_profile::Paths::from((profile, directory.path().to_path_buf())),
                )),
            })
            .id();
        let tick = app
            .world()
            .entity(owner)
            .get_ref::<vmux_profile::McpCredentials>()
            .unwrap()
            .last_changed();
        app.world_mut()
            .entity_mut(owner)
            .insert(super::McpObservationVersion {
                next: 0,
                current: 0,
                source_tick: Some(tick),
                valid: true,
            });
        app.world_mut().spawn((
            Name::new("Linear"),
            super::McpCatalogServer {
                id: "linear".into(),
                url: "https://mcp.linear.app/mcp".into(),
                scopes: Vec::new(),
                ..Default::default()
            },
            super::McpServerClaim::default(),
            super::McpServerFacts {
                occupied,
                owned,
                authenticated,
                readable,
                account: None,
            },
        ));
        let target = app
            .world_mut()
            .spawn(McpPageState {
                generation: 1,
                owner: Some(owner),
                loaded: true,
                ..Default::default()
            })
            .id();
        app.world_mut().trigger(UiEvent {
            page: target,
            payload: McpServerRequest {
                id: "linear".into(),
            },
        });
        app.world_mut().trigger(UiEvent {
            page: target,
            payload: McpServerRequest {
                id: "linear".into(),
            },
        });
        app.world_mut().flush();
        let operation = app
            .world()
            .get::<EntityTarget<McpConnectionOperation>>(target)
            .map(|target| Entity::from(*target));
        let queued = operation.and_then(|entity| app.world().get::<PendingMcpOperation>(entity));
        assert_eq!(queued.map(|operation| operation.disconnect), expected);
        if let Some(queued) = queued {
            assert_eq!(queued.generation, 2);
            assert_eq!(queued.owner, owner);
            assert_eq!(
                app.world().get::<McpPageState>(target).unwrap().generation,
                2
            );
        }
    }
}

#[test]
fn one_server_binding_refuses_a_second_page_admission() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::McpConnectionPlugin,
    ));
    let directory = tempfile::tempdir().unwrap();
    let profile = vmux_profile::Profile::from("admission-contract");
    let owner = app
        .world_mut()
        .spawn(vmux_profile::McpCredentials {
            access: McpCredentialAccess::default(),
            storage: McpCredentialStorage::from((
                profile.clone(),
                vmux_profile::Paths::from((profile, directory.path().to_path_buf())),
            )),
        })
        .id();
    let tick = app
        .world()
        .entity(owner)
        .get_ref::<vmux_profile::McpCredentials>()
        .unwrap()
        .last_changed();
    app.world_mut()
        .entity_mut(owner)
        .insert(super::McpObservationVersion {
            next: 0,
            current: 0,
            source_tick: Some(tick),
            valid: true,
        });
    app.world_mut().spawn((
        Name::new("Linear"),
        super::McpCatalogServer {
            id: "linear".into(),
            url: "https://mcp.linear.app/mcp".into(),
            scopes: Vec::new(),
            ..Default::default()
        },
        super::McpServerClaim::default(),
        super::McpServerFacts {
            occupied: false,
            owned: false,
            authenticated: false,
            readable: true,
            account: None,
        },
    ));
    let first = app
        .world_mut()
        .spawn(McpPageState {
            generation: 1,
            owner: Some(owner),
            ..Default::default()
        })
        .id();
    let second = app
        .world_mut()
        .spawn(McpPageState {
            generation: 1,
            owner: Some(owner),
            ..Default::default()
        })
        .id();
    app.world_mut().trigger(UiEvent {
        page: first,
        payload: McpServerRequest {
            id: "linear".into(),
        },
    });
    app.world_mut().trigger(UiEvent {
        page: second,
        payload: McpServerRequest {
            id: "linear".into(),
        },
    });
    app.world_mut().flush();
    assert!(
        app.world()
            .get::<EntityTarget<McpConnectionOperation>>(first)
            .is_some()
    );
    assert!(
        app.world()
            .get::<EntityTarget<McpConnectionOperation>>(second)
            .is_none()
    );
}

#[test]
fn cancelling_detaches_old_operation_and_reports_cancellation_once() {
    let recorded = Arc::new(Mutex::new(Vec::new()));
    let received = recorded.clone();
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        vmux_ecs::OperationPlugin,
        vmux_job::JobsPlugin,
        ObservationIoPlugin,
        crate::McpRegistryPlugin,
        super::McpConnectionPlugin,
    ))
    .add_observer(move |event: On<ConnectorConnectionCompleted>| {
        received.lock().unwrap().push(event.event().0.clone());
    });
    let cancellation = Cancellation::default();
    let owner = app.world_mut().spawn_empty().id();
    let server = app
        .world_mut()
        .spawn((
            super::McpCatalogServer {
                id: "github".into(),
                url: "https://api.githubcopilot.com/mcp/".into(),
                ..Default::default()
            },
            super::McpServerClaim::default(),
        ))
        .id();
    let view = app
        .world_mut()
        .spawn(McpPageState {
            generation: 1,
            owner: Some(owner),
            pending: true,
            ..Default::default()
        })
        .id();
    let operation = app
        .world_mut()
        .spawn((
            McpConnectionOperation,
            OperationTarget::new(view),
            EntityTarget::<super::McpCatalogServer>::new(server),
            cancellation.clone(),
            PendingMcpOperation {
                generation: 1,
                owner,
                id: "github".into(),
                disconnect: false,
            },
        ))
        .id();
    app.world_mut()
        .entity_mut(view)
        .insert(EntityTarget::<McpConnectionOperation>::new(operation));
    app.world_mut()
        .entity_mut(server)
        .insert(super::McpServerClaim {
            operation: Some(operation),
        });
    app.world_mut().trigger(UiEvent {
        page: view,
        payload: McpServerCancelRequest,
    });
    app.update();
    assert!(cancellation.0.load(Ordering::Acquire));
    assert_eq!(recorded.lock().unwrap().len(), 1);
    assert!(!recorded.lock().unwrap()[0].success);
    assert_eq!(
        app.world()
            .get::<super::McpServerClaim>(server)
            .unwrap()
            .operation,
        None
    );
    assert!(
        app.world()
            .get::<EntityTarget<McpConnectionOperation>>(view)
            .is_none()
    );
}
