use std::thread;
use std::time::Duration;

use bevy_ecs::system::SystemState;
use lsp_types::ServerCapabilities;
use vmux_ecs::OperationState;
use vmux_ecs::time::{Clock, Deadline};
use vmux_test::{Driver, TestCorePlugins};

use super::{Harness, Probe};
use crate::request::RequestTimeout;
use crate::*;

#[test]
fn replacing_one_owner_binding_does_not_resurrect_pending_or_retained_requests() {
    for retained in [false, true] {
        let mut harness = Harness::new();
        let owner = harness.owners[0];
        let document = harness.app.world().get::<DocumentBinding>(owner).unwrap().0;
        let shared_owner = harness
            .app
            .world_mut()
            .spawn(DocumentBinding(document))
            .id();
        let previous = harness.request(0);
        let shared = harness.request_from(shared_owner);
        let other_root = harness.request(1);
        if retained {
            harness.probes[0].reply(serde_json::json!({"result": 42}));
            harness.app.update();
            assert!(harness.app.world().get::<Response>(previous).is_some());
        }
        harness
            .app
            .world_mut()
            .entity_mut(owner)
            .remove::<DocumentBinding>();
        harness
            .app
            .world_mut()
            .entity_mut(owner)
            .insert(DocumentBinding(document));
        harness.app.update();
        assert!(harness.app.world().get::<Response>(previous).is_none());
        if !retained {
            Driver(&mut harness.app).assert_operation(previous, OperationState::Canceled);
            assert_eq!(harness.probes[0].canceled(), [1]);
        }
        assert_ne!(
            harness.app.world().get::<OperationState>(shared),
            Some(&OperationState::Canceled)
        );
        assert_ne!(
            harness.app.world().get::<OperationState>(other_root),
            Some(&OperationState::Canceled)
        );
        assert_eq!(
            harness
                .app
                .world()
                .get::<DocumentBinding>(shared_owner)
                .unwrap()
                .0,
            document
        );
    }
}

#[test]
fn removing_one_root_cancels_its_wire_work_and_preserves_another_root() {
    let mut harness = Harness::new();
    let first = harness.request(0);
    let second = harness.request(1);
    harness
        .app
        .world_mut()
        .entity_mut(harness.roots[0])
        .despawn();
    harness.probes[1].reply(serde_json::json!({ "result": "other root" }));
    harness.app.update();
    Driver(&mut harness.app).assert_operation(first, OperationState::Canceled);
    Driver(&mut harness.app).assert_operation(second, OperationState::Succeeded);
    assert_eq!(harness.probes[0].canceled(), vec![1]);
    assert!(harness.probes[1].canceled().is_empty());
    assert!(harness.app.world().get::<Response>(first).is_none());
    assert_eq!(
        harness.app.world().get::<Response>(second).unwrap().0["result"],
        "other root"
    );
}

#[test]
fn server_start_completion_and_stop_use_current_launch_identity() {
    let mut app = App::new();
    app.add_plugins((TestCorePlugins, LspPlugin));
    let root = app
        .world_mut()
        .spawn((Root, vmux_ecs::Cwd("/one".into())))
        .id();
    let server = app
        .world_mut()
        .spawn((
            Server,
            ServerKey {
                root: "/one".into(),
                command: "server".into(),
                ..Default::default()
            },
            StartServer,
            ChildOf(root),
        ))
        .id();
    app.update();
    let launches = Driver(&mut app).drain_messages::<LaunchServer>();
    assert_eq!(launches.len(), 1);
    let launch = &launches[0];
    app.world_mut()
        .entity_mut(launch.operation)
        .insert(ServerCompleted::from((
            launch.clone(),
            Ok(Probe::default().transport()),
        )));
    app.update();
    assert!(app.world().get::<Transport>(server).is_some());
    Driver(&mut app).assert_operation(launch.operation, OperationState::Succeeded);
    app.world_mut().entity_mut(server).insert(StartServer);
    app.update();
    assert!(Driver(&mut app).drain_messages::<LaunchServer>().is_empty());
    let document = app
        .world_mut()
        .spawn((
            Document { version: 1 },
            DocumentPath("/one/file.rs".into()),
            ChildOf(server),
        ))
        .id();
    app.world_mut().write_message(StopServer { server });
    app.update();
    assert!(app.world().get::<Transport>(server).is_none());
    assert!(app.world().get::<Stopped>(server).is_some());
    assert!(app.world().get_entity(document).is_err());
    Driver(&mut app).assert_operation(launch.operation, OperationState::Succeeded);
}

#[test]
fn root_change_discards_startup_and_keeps_another_root_running() {
    let mut harness = Harness::new();
    harness
        .app
        .world_mut()
        .entity_mut(harness.servers[0])
        .remove::<Transport>()
        .insert(StartServer);
    harness.app.update();
    let launches = Driver(&mut harness.app).drain_messages::<LaunchServer>();
    assert_eq!(launches.len(), 1);
    harness
        .app
        .world_mut()
        .entity_mut(launches[0].operation)
        .insert(ServerCompleted::from((
            launches[0].clone(),
            Ok(Probe::default().transport()),
        )));
    harness
        .app
        .world_mut()
        .get_mut::<vmux_ecs::Cwd>(harness.roots[0])
        .unwrap()
        .0 = "/changed".into();
    harness.app.update();
    assert!(harness.app.world().get_entity(harness.servers[0]).is_err());
    assert!(
        harness
            .app
            .world()
            .get::<Transport>(harness.servers[1])
            .is_some()
    );
}

#[test]
fn canceled_startup_can_retry_without_completion_and_cannot_replace_the_new_start() {
    for stopped in [false, true] {
        let mut app = App::new();
        app.add_plugins((TestCorePlugins, LspPlugin));
        let root = app
            .world_mut()
            .spawn((Root, vmux_ecs::Cwd("/one".into())))
            .id();
        let server = app
            .world_mut()
            .spawn((
                Server,
                ServerKey {
                    root: "/one".into(),
                    command: "server".into(),
                    ..Default::default()
                },
                StartServer,
                ChildOf(root),
            ))
            .id();
        app.update();
        let old = Driver(&mut app)
            .drain_messages::<LaunchServer>()
            .pop()
            .unwrap();
        if stopped {
            app.world_mut().write_message(StopServer { server });
        } else {
            app.world_mut()
                .entity_mut(old.operation)
                .insert(OperationState::Canceled);
        }
        app.update();
        app.world_mut().entity_mut(server).insert(StartServer);
        app.update();
        let new = Driver(&mut app)
            .drain_messages::<LaunchServer>()
            .pop()
            .unwrap();
        let old_operation = old.operation;
        let new_operation = new.operation;
        app.world_mut()
            .entity_mut(new_operation)
            .insert(ServerCompleted::from((
                old.clone(),
                Ok(Probe::default().transport()),
            )));
        app.update();
        assert!(app.world().get::<Transport>(server).is_none());
        assert_eq!(
            Driver(&mut app).operation_state(new_operation),
            Some(OperationState::Pending)
        );
        let transport = Probe::default().transport();
        let identity = transport.identity;
        app.world_mut()
            .entity_mut(new_operation)
            .insert(ServerCompleted::from((new, Ok(transport))));
        app.world_mut()
            .entity_mut(old_operation)
            .insert(ServerCompleted::from((
                old,
                Ok(Probe::default().transport()),
            )));
        app.update();
        assert_eq!(
            app.world().get::<Transport>(server).unwrap().identity,
            identity
        );
        Driver(&mut app).assert_operation(old_operation, OperationState::Canceled);
        Driver(&mut app).assert_operation(new_operation, OperationState::Succeeded);
    }
}

#[test]
fn full_semantic_requests_require_full_support_in_both_provider_variants() {
    for registration in [false, true] {
        for (full, enabled) in [
            (None, false),
            (
                Some(lsp_types::SemanticTokensFullOptions::Bool(false)),
                false,
            ),
            (Some(lsp_types::SemanticTokensFullOptions::Bool(true)), true),
            (
                Some(lsp_types::SemanticTokensFullOptions::Delta { delta: Some(true) }),
                true,
            ),
            (
                Some(lsp_types::SemanticTokensFullOptions::Delta { delta: Some(false) }),
                true,
            ),
            (
                Some(lsp_types::SemanticTokensFullOptions::Delta { delta: None }),
                true,
            ),
        ] {
            let options = lsp_types::SemanticTokensOptions {
                range: Some(true),
                full,
                ..Default::default()
            };
            let provider = if registration {
                lsp_types::SemanticTokensServerCapabilities::SemanticTokensRegistrationOptions(
                    lsp_types::SemanticTokensRegistrationOptions {
                        semantic_tokens_options: options,
                        text_document_registration_options: Default::default(),
                        static_registration_options: Default::default(),
                    },
                )
            } else {
                lsp_types::SemanticTokensServerCapabilities::SemanticTokensOptions(options)
            };
            let mut harness = Harness::new();
            let probe = Probe::with_capabilities(ServerCapabilities {
                semantic_tokens_provider: Some(provider),
                ..Default::default()
            });
            harness
                .app
                .world_mut()
                .entity_mut(harness.servers[0])
                .insert(probe.transport());
            harness.reopen(0, "semantic input");
            let mut state = SystemState::<Lookup>::new(harness.app.world_mut());
            let request = state.get_mut(harness.app.world_mut()).unwrap().request(
                harness.owners[0],
                Path::new("/shared.rs"),
                "textDocument/semanticTokens/full",
                serde_json::json!({}),
            );
            assert_eq!(request.is_some(), enabled);
            assert_eq!(probe.pending.lock().unwrap().len(), usize::from(enabled));
        }
    }
}

#[test]
fn navigation_capabilities_honor_disabled_providers() {
    for (provider, method) in [
        ("declarationProvider", "textDocument/declaration"),
        ("typeDefinitionProvider", "textDocument/typeDefinition"),
        ("implementationProvider", "textDocument/implementation"),
    ] {
        for (value, enabled) in [
            (serde_json::json!(false), false),
            (serde_json::json!(true), true),
            (serde_json::json!({}), true),
        ] {
            let mut values = serde_json::Map::new();
            values.insert(provider.into(), value);
            let capabilities: ServerCapabilities =
                serde_json::from_value(Value::Object(values)).unwrap();
            assert_eq!(
                MethodProvided::from((Capabilities(&capabilities), method)).0,
                enabled
            );
        }
    }
}

#[test]
fn replacing_a_transport_invalidates_pending_and_retained_responses() {
    for completed in [false, true] {
        let mut harness = Harness::new();
        let old = harness.request(0);
        if completed {
            harness.probes[0].reply(serde_json::json!({ "result": "old" }));
            harness.app.update();
            assert!(harness.app.world().get::<Response>(old).is_some());
        }
        let replacement = Probe::with_capabilities(harness.probes[0].capabilities.clone());
        harness
            .app
            .world_mut()
            .entity_mut(harness.servers[0])
            .insert(replacement.transport());
        let mut lookup = SystemState::<Lookup>::new(harness.app.world_mut());
        assert!(
            lookup
                .get_mut(harness.app.world_mut())
                .unwrap()
                .request(
                    harness.owners[0],
                    Path::new("/shared.rs"),
                    "textDocument/definition",
                    serde_json::json!({}),
                )
                .is_none()
        );
        assert!(replacement.pending.lock().unwrap().is_empty());
        if !completed {
            harness.probes[0].reply(serde_json::json!({ "result": "old" }));
        }
        harness.app.update();
        assert!(harness.app.world().get::<Response>(old).is_none());
        assert_eq!(
            harness.app.world().get::<OperationState>(old),
            Some(if completed {
                &OperationState::Succeeded
            } else {
                &OperationState::Canceled
            })
        );
        if !completed {
            assert_eq!(harness.probes[0].canceled(), vec![1]);
        }
        harness.reopen(0, "unsaved replacement text");
        let new = harness.request(0);
        let calls = replacement.calls();
        assert_eq!(calls.len(), 2);
        assert_eq!(calls[0].0, "textDocument/didOpen");
        assert_eq!(
            calls[0].1["textDocument"]["text"],
            "unsaved replacement text"
        );
        assert_eq!(calls[1].0, "textDocument/definition");
        replacement.reply(serde_json::json!({ "result": "replacement" }));
        harness.app.update();
        Driver(&mut harness.app).assert_operation(new, OperationState::Succeeded);
        assert_eq!(
            harness.app.world().get::<Response>(new).unwrap().0["result"],
            "replacement"
        );
    }
}

#[test]
fn completed_responses_are_invalidated_when_the_requesting_owner_rebinds() {
    let mut harness = Harness::new();
    let request = harness.request(0);
    harness.probes[0].reply(serde_json::json!({ "result": "accepted" }));
    harness.app.update();
    assert!(harness.app.world().get::<Response>(request).is_some());
    let replacement = harness
        .app
        .world_mut()
        .spawn((
            Document { version: 1 },
            DocumentPath("/shared.rs".into()),
            ChildOf(harness.servers[0]),
        ))
        .id();
    harness
        .app
        .world_mut()
        .entity_mut(harness.owners[0])
        .insert(DocumentBinding(replacement));
    harness.app.update();
    assert!(harness.app.world().get::<Response>(request).is_none());
    Driver(&mut harness.app).assert_operation(request, OperationState::Succeeded);
}

#[test]
fn explicit_null_error_field_in_json_rpc_response_succeeds() {
    let mut harness = Harness::new();
    let request = harness.request(0);
    harness.probes[0].reply(serde_json::json!({
        "jsonrpc": "2.0",
        "id": 1,
        "result": { "ok": true },
        "error": null
    }));
    harness.app.update();
    Driver(&mut harness.app).assert_operation(request, OperationState::Succeeded);
    assert_eq!(
        harness.app.world().get::<Response>(request).unwrap().0["result"]["ok"],
        true
    );
}

#[test]
fn closing_a_bound_document_drops_matching_pending_open_in_same_frame() {
    let mut harness = Harness::new();
    let owner = harness.owners[0];
    let waiting = harness
        .app
        .world_mut()
        .spawn((
            Server,
            ServerKey {
                root: "/one".into(),
                command: "waiting".into(),
                ..Default::default()
            },
            ChildOf(harness.roots[0]),
        ))
        .id();
    harness.app.world_mut().entity_mut(owner).insert((
        OpenDocument {
            server: waiting,
            path: "/shared.rs".into(),
            language: "rust".into(),
            text: "updated".into(),
            revision: None,
        },
        DocumentFailure("stale".into()),
    ));
    harness.app.update();
    assert!(harness.app.world().get::<OpenDocument>(owner).is_some());

    let waiting_probe = Probe::default();
    harness
        .app
        .world_mut()
        .entity_mut(waiting)
        .insert(waiting_probe.transport());
    harness.app.world_mut().write_message(CloseDocument {
        owner,
        path: "/shared.rs".into(),
    });
    harness.app.update();

    assert!(harness.app.world().get::<DocumentBinding>(owner).is_none());
    assert!(harness.app.world().get::<OpenDocument>(owner).is_none());
    assert!(harness.app.world().get::<DocumentFailure>(owner).is_none());
    assert!(waiting_probe.calls().is_empty());
    let methods: Vec<_> = harness.probes[0]
        .calls()
        .into_iter()
        .map(|(method, _)| method)
        .collect();
    assert_eq!(methods, vec!["textDocument/didClose"]);

    let stale_doc = harness.app.world_mut().spawn_empty().id();
    harness.app.world_mut().entity_mut(owner).insert((
        DocumentBinding(stale_doc),
        OpenDocument {
            server: harness.servers[0],
            path: "/missing.rs".into(),
            language: "rust".into(),
            text: "pending".into(),
            revision: None,
        },
        DocumentFailure("stale".into()),
    ));
    harness.app.world_mut().write_message(CloseDocument {
        owner,
        path: "/missing.rs".into(),
    });
    harness.app.update();

    assert!(harness.app.world().get::<OpenDocument>(owner).is_none());
    assert!(harness.app.world().get::<DocumentFailure>(owner).is_none());
}

#[test]
fn stalled_request_times_out_via_deadline_clock_without_wall_clock_sleep() {
    let mut harness = Harness::new();
    harness.app.insert_resource(Clock::fake(1_000));
    let world = harness.app.world_mut();
    world
        .query::<&mut RequestPolicy>()
        .single_mut(world)
        .unwrap()
        .timeout = Duration::from_secs(5);
    let request = harness.request_from(harness.owners[0]);
    harness.app.update();
    assert!(
        harness
            .app
            .world()
            .get::<Deadline<RequestTimeout>>(request)
            .is_some()
    );
    assert!(harness.app.world().get::<PendingCall>(request).is_some());

    Driver(&mut harness.app).advance(Duration::from_secs(5));
    harness.app.update();

    assert!(harness.app.world().get::<PendingCall>(request).is_none());
    assert!(
        harness
            .app
            .world()
            .get::<Deadline<RequestTimeout>>(request)
            .is_none()
    );
    Driver(&mut harness.app).assert_operation(request, OperationState::Failed);
}

#[test]
fn request_timeout_ignores_wall_clock_sleep_and_fires_on_single_update_when_fake_clock_advances() {
    let mut harness = Harness::new();
    harness.app.insert_resource(Clock::fake(1_000));
    let world = harness.app.world_mut();
    world
        .query::<&mut RequestPolicy>()
        .single_mut(world)
        .unwrap()
        .timeout = Duration::from_millis(5);
    let request = harness.request_from(harness.owners[0]);
    harness.app.update();

    thread::sleep(Duration::from_millis(20));
    harness.app.update();
    assert!(harness.app.world().get::<PendingCall>(request).is_some());
    assert!(matches!(
        Driver(&mut harness.app).operation_state(request),
        Some(OperationState::Pending | OperationState::Running)
    ));

    Driver(&mut harness.app).advance(Duration::from_millis(5));
    assert!(harness.app.world().get::<PendingCall>(request).is_none());
    assert!(
        harness
            .app
            .world()
            .get::<Deadline<RequestTimeout>>(request)
            .is_none()
    );
    Driver(&mut harness.app).assert_operation(request, OperationState::Failed);
}
