use super::{Harness, Probe};
use crate::*;

#[test]
fn closing_an_unbound_document_cancels_its_open_without_canceling_other_waiting_owners() {
    let mut harness = Harness::new();
    harness
        .app
        .world_mut()
        .entity_mut(harness.servers[0])
        .remove::<Transport>();
    let mut owners = Vec::new();
    for path in ["/canceled.rs", "/waiting.rs"] {
        owners.push(
            harness
                .app
                .world_mut()
                .spawn(OpenDocument {
                    server: harness.servers[0],
                    path: path.into(),
                    language: "rust".into(),
                    text: "current text".into(),
                    revision: None,
                })
                .id(),
        );
    }
    harness.app.update();
    assert!(harness.app.world().get::<OpenDocument>(owners[0]).is_some());
    assert!(
        harness
            .app
            .world()
            .get::<DocumentBinding>(owners[0])
            .is_none()
    );
    harness.app.world_mut().write_message(CloseDocument {
        owner: owners[0],
        path: "/canceled.rs".into(),
    });
    harness.app.update();
    let replacement = Probe::default();
    harness
        .app
        .world_mut()
        .entity_mut(harness.servers[0])
        .insert(Transport::new(replacement.clone()));
    harness.app.update();
    assert!(harness.app.world().get::<OpenDocument>(owners[0]).is_none());
    assert!(
        harness
            .app
            .world()
            .get::<DocumentBinding>(owners[0])
            .is_none()
    );
    assert!(
        harness
            .app
            .world()
            .get::<DocumentBinding>(owners[1])
            .is_some()
    );
    let calls = replacement.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].0, "textDocument/didOpen");
    assert_eq!(calls[0].1["textDocument"]["uri"], "file:///waiting.rs");
}

#[test]
fn public_document_requests_share_owners_close_once_and_reopen_with_a_new_version() {
    let mut harness = Harness::new();
    let path = PathBuf::from("/public.rs");
    let revision = uuid::Uuid::new_v4();
    let first = harness
        .app
        .world_mut()
        .spawn(OpenDocument {
            server: harness.servers[0],
            path: path.clone(),
            language: "rust".into(),
            text: "fn first() {}".into(),
            revision: Some(revision),
        })
        .id();
    harness.app.update();
    let document = harness
        .app
        .world()
        .get::<DocumentBinding>(first)
        .unwrap()
        .document();
    assert_eq!(
        harness
            .app
            .world()
            .get::<DocumentApplied>(first)
            .unwrap()
            .revision,
        Some(revision)
    );
    let second = harness
        .app
        .world_mut()
        .spawn(OpenDocument {
            server: harness.servers[0],
            path: path.clone(),
            language: "rust".into(),
            text: "fn first() {}".into(),
            revision: None,
        })
        .id();
    harness.app.update();
    harness.app.world_mut().write_message(CloseDocument {
        owner: first,
        path: path.clone(),
    });
    harness.app.update();
    harness.app.world_mut().write_message(ChangeDocument {
        owner: second,
        path: path.clone(),
        text: "fn second() {}".into(),
        revision: None,
    });
    harness.app.update();
    harness.app.world_mut().write_message(CloseDocument {
        owner: second,
        path: path.clone(),
    });
    harness.app.update();
    harness
        .app
        .world_mut()
        .entity_mut(first)
        .insert(OpenDocument {
            server: harness.servers[0],
            path: path.clone(),
            language: "rust".into(),
            text: "fn reopened() {}".into(),
            revision: None,
        });
    harness.app.update();
    let calls = harness.probes[0].calls.lock().unwrap();
    assert_eq!(
        calls
            .iter()
            .map(|(method, _)| method.as_str())
            .collect::<Vec<_>>(),
        [
            "textDocument/didOpen",
            "textDocument/didChange",
            "textDocument/didClose",
            "textDocument/didOpen"
        ]
    );
    assert_eq!(calls[0].1["textDocument"]["text"], "fn first() {}");
    assert_eq!(calls[1].1["contentChanges"][0]["text"], "fn second() {}");
    assert_eq!(calls[3].1["textDocument"]["version"], 3);
    assert_eq!(calls[3].1["textDocument"]["text"], "fn reopened() {}");
    assert_eq!(
        harness
            .app
            .world()
            .get::<DocumentBinding>(first)
            .unwrap()
            .document(),
        document
    );
    assert!(harness.app.world().get::<DocumentBinding>(second).is_none());
    assert!(harness.probes[1].calls.lock().unwrap().is_empty());
}

#[test]
fn closing_a_pending_replacement_preserves_the_existing_binding_and_other_pending_paths() {
    for cancel_replacement in [true, false] {
        let mut harness = Harness::new();
        let owner = harness.owners[0];
        let original = harness
            .app
            .world()
            .get::<DocumentBinding>(owner)
            .unwrap()
            .document();
        let waiting = harness
            .app
            .world_mut()
            .spawn((
                Server,
                ServerKey::new("/one", "waiting"),
                ChildOf(harness.roots[0]),
            ))
            .id();
        harness
            .app
            .world_mut()
            .entity_mut(owner)
            .insert(OpenDocument {
                server: waiting,
                path: "/replacement.rs".into(),
                language: "rust".into(),
                text: "replacement".into(),
                revision: None,
            });
        harness.app.update();
        harness.app.world_mut().write_message(CloseDocument {
            owner,
            path: if cancel_replacement {
                "/replacement.rs"
            } else {
                "/unrelated.rs"
            }
            .into(),
        });
        harness.app.update();
        let probe = Probe::default();
        harness
            .app
            .world_mut()
            .entity_mut(waiting)
            .insert(Transport::new(probe.clone()));
        harness.app.update();
        let binding = harness.app.world().get::<DocumentBinding>(owner).unwrap();
        if cancel_replacement {
            assert_eq!(binding.document(), original);
            assert!(probe.calls.lock().unwrap().is_empty());
        } else {
            assert_eq!(
                harness
                    .app
                    .world()
                    .get::<DocumentPath>(binding.document())
                    .unwrap()
                    .0,
                PathBuf::from("/replacement.rs")
            );
            let calls = probe.calls.lock().unwrap();
            assert_eq!(calls.len(), 1);
            assert_eq!(calls[0].0, "textDocument/didOpen");
            assert_eq!(calls[0].1["textDocument"]["uri"], "file:///replacement.rs");
        }
    }
}

#[test]
fn retained_alias_diagnostics_expire_when_a_competing_document_opens() {
    for exact in [false, true] {
        let mut harness = Harness::new();
        let owner = harness.owners[0];
        let document = harness
            .app
            .world()
            .get::<DocumentBinding>(owner)
            .unwrap()
            .document();
        harness
            .app
            .world_mut()
            .entity_mut(document)
            .insert(DiagnosticPath("/physical/shared.rs".into()));
        let sender = harness.diagnostics(0);
        sender.send(ReceivedDiagnostics {
            path: "/physical/shared.rs".into(),
            diagnostics: vec![lsp_types::Diagnostic {
                message: "accepted".into(),
                ..Default::default()
            }],
            version: Some(1),
            server: None,
            transport: None,
        });
        harness.app.update();
        assert_eq!(
            harness
                .app
                .world()
                .get::<Diagnostics>(document)
                .unwrap()
                .items()[0]
                .message,
            "accepted"
        );
        let competitor = harness
            .app
            .world_mut()
            .spawn(OpenDocument {
                server: harness.servers[0],
                path: if exact {
                    "/physical/shared.rs"
                } else {
                    "/competitor.rs"
                }
                .into(),
                language: "rust".into(),
                text: "competitor".into(),
                revision: None,
            })
            .id();
        harness.app.update();
        if !exact {
            let competing_document = harness
                .app
                .world()
                .get::<DocumentBinding>(competitor)
                .unwrap()
                .document();
            harness
                .app
                .world_mut()
                .entity_mut(competing_document)
                .insert(DiagnosticPath("/physical/shared.rs".into()));
        }
        let mut state = bevy_ecs::system::SystemState::<Lookup>::new(harness.app.world_mut());
        assert!(
            state
                .get_mut(harness.app.world_mut())
                .unwrap()
                .diagnostics(owner)
                .is_none()
        );
        harness.app.update();
        assert!(harness.app.world().get::<Diagnostics>(document).is_none());
        assert!(harness.app.world().get::<Ticket>(document).is_none());
    }
}

#[test]
fn diagnostic_paths_prefer_exact_documents_and_retire_changed_or_ambiguous_aliases() {
    let mut harness = Harness::new();
    let sender = harness.diagnostics(0);
    let document = harness
        .app
        .world()
        .get::<DocumentBinding>(harness.owners[0])
        .unwrap()
        .document();
    harness
        .app
        .world_mut()
        .entity_mut(document)
        .insert(DiagnosticPath("/physical/shared.rs".into()));
    sender.send(ReceivedDiagnostics {
        path: "/physical/shared.rs".into(),
        diagnostics: vec![lsp_types::Diagnostic {
            message: "alternate".into(),
            ..Default::default()
        }],
        version: Some(1),
        server: None,
        transport: None,
    });
    harness.app.update();
    assert_eq!(
        harness
            .app
            .world()
            .get::<Diagnostics>(document)
            .unwrap()
            .items()[0]
            .message,
        "alternate"
    );
    harness
        .app
        .world_mut()
        .entity_mut(document)
        .insert(DiagnosticPath("/changed/shared.rs".into()));
    harness.app.update();
    assert!(harness.app.world().get::<Diagnostics>(document).is_none());
    let exact_owner = harness
        .app
        .world_mut()
        .spawn(OpenDocument {
            server: harness.servers[0],
            path: "/physical/shared.rs".into(),
            language: "rust".into(),
            text: "current".into(),
            revision: None,
        })
        .id();
    harness.app.update();
    let exact = harness
        .app
        .world()
        .get::<DocumentBinding>(exact_owner)
        .unwrap()
        .document();
    harness
        .app
        .world_mut()
        .entity_mut(document)
        .insert(DiagnosticPath("/physical/shared.rs".into()));
    sender.send(ReceivedDiagnostics {
        path: "/physical/shared.rs".into(),
        diagnostics: vec![lsp_types::Diagnostic {
            message: "exact".into(),
            ..Default::default()
        }],
        version: Some(1),
        server: None,
        transport: None,
    });
    harness.app.update();
    assert_eq!(
        harness
            .app
            .world()
            .get::<Diagnostics>(exact)
            .unwrap()
            .items()[0]
            .message,
        "exact"
    );
    assert!(harness.app.world().get::<Diagnostics>(document).is_none());
    harness.app.world_mut().write_message(CloseDocument {
        owner: exact_owner,
        path: "/physical/shared.rs".into(),
    });
    let alias_owner = harness
        .app
        .world_mut()
        .spawn(OpenDocument {
            server: harness.servers[0],
            path: "/second-alias.rs".into(),
            language: "rust".into(),
            text: "current".into(),
            revision: None,
        })
        .id();
    harness.app.update();
    let alias = harness
        .app
        .world()
        .get::<DocumentBinding>(alias_owner)
        .unwrap()
        .document();
    harness
        .app
        .world_mut()
        .entity_mut(alias)
        .insert(DiagnosticPath("/physical/shared.rs".into()));
    sender.send(ReceivedDiagnostics {
        path: "/physical/shared.rs".into(),
        diagnostics: vec![lsp_types::Diagnostic {
            message: "ambiguous".into(),
            ..Default::default()
        }],
        version: Some(1),
        server: None,
        transport: None,
    });
    harness.app.update();
    assert!(harness.app.world().get::<Diagnostics>(document).is_none());
    assert!(harness.app.world().get::<Diagnostics>(alias).is_none());
    assert!(harness.app.world().get::<Diagnostics>(exact).is_none());
}

#[test]
fn shared_diagnostics_reject_closed_versions_and_replaced_connections_without_clearing_another_root()
 {
    let mut harness = Harness::new();
    let first = harness.diagnostics(0);
    let second = harness.diagnostics(1);
    first.publish_fixture(Some(1), "first");
    second.publish_fixture(Some(1), "other");
    harness.app.update();
    let previous = harness
        .app
        .world()
        .get::<DocumentBinding>(harness.owners[0])
        .unwrap()
        .document();
    let other = harness
        .app
        .world()
        .get::<DocumentBinding>(harness.owners[1])
        .unwrap()
        .document();
    assert_eq!(
        harness
            .app
            .world()
            .get::<Diagnostics>(previous)
            .unwrap()
            .items()[0]
            .message,
        "first"
    );
    first.publish_fixture(None, "queued before close");
    harness.app.world_mut().write_message(CloseDocument {
        owner: harness.owners[0],
        path: "/shared.rs".into(),
    });
    harness
        .app
        .world_mut()
        .entity_mut(harness.owners[0])
        .insert(OpenDocument {
            server: harness.servers[0],
            path: "/shared.rs".into(),
            language: "rust".into(),
            text: "current".into(),
            revision: None,
        });
    harness.app.update();
    assert!(harness.app.world().get::<Diagnostics>(previous).is_none());
    first.publish_fixture(Some(1), "late closed version");
    harness.app.update();
    assert!(harness.app.world().get::<Diagnostics>(previous).is_none());
    first.publish_fixture(Some(2), "current");
    harness.app.update();
    assert_eq!(
        harness
            .app
            .world()
            .get::<Diagnostics>(previous)
            .unwrap()
            .items()[0]
            .message,
        "current"
    );
    harness
        .app
        .world_mut()
        .entity_mut(harness.servers[0])
        .insert(Transport::new(Probe::default()));
    first.publish_fixture(Some(2), "old connection");
    second.publish_fixture(Some(1), "still current");
    harness.app.update();
    assert!(harness.app.world().get::<Diagnostics>(previous).is_none());
    assert_eq!(
        harness
            .app
            .world()
            .get::<Diagnostics>(other)
            .unwrap()
            .items()[0]
            .message,
        "still current"
    );
}
