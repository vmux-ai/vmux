use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::time::Duration;

use super::*;
use crate::edit::highlight_cache::HighlightCache;
use crate::host::editor::{Edit, EditorBundle};
use crate::host::encoding::DecodedText;
use crate::host::language::{LanguagePlugin, LspChangeElapsed};
use vmux_lsp::{StartServer, Stopped};
use vmux_path::PathIdentity;

#[test]
#[cfg(unix)]
fn resolved_diagnostic_paths_reach_views_opened_through_a_file_alias() {
    let mut fixture = RestartFixture::new();
    let path = fixture.roots[0].join("main.rs");
    let alias = fixture.roots[0].join("linked.rs");
    symlink(&path, &alias).unwrap();
    let owner = fixture.views[0];
    fixture.app.world_mut().entity_mut(owner).insert((
        FileView {
            path: alias.clone(),
        },
        EditorBundle::from((
            crate::edit::Document::from((
                alias.clone(),
                "Rust".into(),
                "disk text\n",
                EditMode::Normal,
            )),
            HighlightCache::from((alias.as_path(), true, true)),
            crate::fold::FoldState::default(),
        )),
    ));
    assert_eq!(
        fixture.message(0, "textDocument/didOpen", 1)["params"]["textDocument"]["uri"],
        Option::<String>::from(vmux_lsp::DocumentUri(&alias)).unwrap()
    );
    let server = fixture.app.world().get::<ServerBinding>(owner).unwrap().0;
    let transport = fixture
        .app
        .world()
        .get::<Transport>(server)
        .unwrap()
        .identity;
    let sender = {
        let mut contexts = fixture.app.world_mut().query::<&LspContext>();
        let base = contexts
            .single(fixture.app.world())
            .unwrap()
            .diagnostics
            .clone();
        vmux_lsp::DiagnosticsSender {
            server: Some(server),
            transport: Some(transport),
            ..base
        }
    };
    let _ = vmux_lsp::DiagnosticsSent::from((
        &sender,
        PathDiagnostics {
            path: PathBuf::from(PathIdentity::resolve(&path)),
            diagnostics: vec![lsp_types::Diagnostic {
                message: "resolved diagnostic".into(),
                ..Default::default()
            }],
            version: Some(1),
            server: None,
            transport: None,
        },
    ));
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<LspDiagnostics>(owner)
            .unwrap()
            .mapped[0]
            .message,
        "resolved diagnostic"
    );
}

#[test]
fn dirty_buffers_synchronize_before_shared_documents_and_metadata_in_the_same_frame() {
    let mut fixture = RestartFixture::new();
    fixture.message(0, "textDocument/didOpen", 1);
    fixture.message(1, "textDocument/didOpen", 1);
    fixture.app.add_plugins(LanguagePlugin).insert_resource(
        bevy_time::TimeUpdateStrategy::ManualDuration(Duration::from_millis(150)),
    );
    let owner = fixture.views[0];
    let document = fixture.app.world().get::<DocumentBinding>(owner).unwrap().0;
    let previous = fixture
        .app
        .world()
        .get::<OpenDoc>(document)
        .unwrap()
        .version;
    let path = fixture.roots[0].join("main.rs");
    fixture.app.world_mut().entity_mut(owner).insert((
        EditorBundle::from((
            crate::edit::Document::from((
                path.clone(),
                "Rust".into(),
                "edited buffer\n",
                EditMode::Normal,
            )),
            HighlightCache::from((path.as_path(), true, true)),
            crate::fold::FoldState::default(),
        )),
        vmux_ecs::Dirty::<LspChangeElapsed>::default(),
    ));
    fixture.app.update();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<OpenDoc>(document)
            .unwrap()
            .version,
        previous + 1
    );
    assert_eq!(
        fixture.app.world().get::<LspInitialized>(owner).unwrap().0,
        previous + 1
    );
    let change = fixture.message(0, "textDocument/didChange", 1);
    assert_eq!(
        change["params"]["contentChanges"][0]["text"],
        "edited buffer\n"
    );
    assert_eq!(fs::read_to_string(path).unwrap(), "disk text\n");
}

#[test]
fn decoded_reload_resynchronizes_before_initial_metadata_requests() {
    for utf16 in [false, true] {
        let mut fixture = RestartFixture::new();
        fixture.message(0, "textDocument/didOpen", 1);
        fixture.message(0, "textDocument/foldingRange", 1);
        let owner = fixture.views[0];
        let path = fixture.roots[0].join("main.rs");
        let text = "decoded replacement\n";
        let mut bytes = Vec::new();
        if utf16 {
            bytes.extend_from_slice(&[0xff, 0xfe]);
            for unit in text.encode_utf16() {
                bytes.extend_from_slice(&unit.to_le_bytes());
            }
        } else {
            bytes.extend_from_slice(text.as_bytes());
        }
        fs::write(&path, bytes).unwrap();
        fixture
            .app
            .world_mut()
            .entity_mut(owner)
            .remove::<EditorBundle>();
        fixture
            .app
            .world_mut()
            .write_message(LspDocumentCloseRequest {
                owner,
                path: path.clone(),
            });
        fixture.app.update();
        let bytes = fs::read(&path).unwrap();
        let decoded = DecodedText::try_from(bytes.as_slice()).unwrap();
        fixture
            .app
            .world_mut()
            .entity_mut(owner)
            .insert(EditorBundle::from((
                crate::edit::Document::from((
                    path.clone(),
                    "Rust".into(),
                    decoded.text.as_str(),
                    EditMode::Normal,
                )),
                HighlightCache::from((path.as_path(), true, true)),
                crate::fold::FoldState::default(),
            )));
        assert_eq!(
            fixture.message(0, "textDocument/didOpen", 2)["params"]["textDocument"]["text"],
            text
        );
        assert_eq!(
            fixture.message(0, "textDocument/foldingRange", 2)["params"]["textDocument"]["uri"],
            LspFileUri::try_from(path.as_path()).unwrap().0
        );
        fixture.message(0, "textDocument/documentSymbol", 2);
        fixture.message(0, "textDocument/semanticTokens/full", 2);
    }
}

#[test]
fn replacing_a_live_transport_reopens_its_unsaved_document_before_requests() {
    let mut fixture = RestartFixture::new();
    fixture.message(0, "textDocument/didOpen", 1);
    fixture.message(1, "textDocument/didOpen", 1);
    let owner = fixture.views[0];
    let other = fixture.views[1];
    let previous = fixture.app.world().get::<DocumentBinding>(owner).unwrap().0;
    let other_document = fixture.app.world().get::<DocumentBinding>(other).unwrap().0;
    let server = fixture.app.world().get::<ServerBinding>(owner).unwrap().0;
    let text = "unsaved text after transport replacement\n";
    Edit::get_mut(fixture.app.world_mut(), owner)
        .unwrap()
        .core
        .apply(crate::edit::EditCommand::ReplaceText(text.into()));
    let revision = Edit::read(fixture.app.world(), owner)
        .unwrap()
        .core
        .revision
        .content;
    fixture
        .app
        .world_mut()
        .write_message(LspDocumentChangeRequest {
            path: fixture.roots[0].join("main.rs"),
            owner,
            text: text.into(),
            revision: Some(revision),
        });
    fixture.message(0, "textDocument/didChange", 1);
    assert_eq!(
        fixture.app.world().get::<LspSynced>(owner).unwrap().0,
        Edit::read(fixture.app.world(), owner)
            .unwrap()
            .core
            .revision
            .content,
    );
    let (transport, captured) = ProbeTransport::transport(
        Default::default(),
        lsp_types::ServerCapabilities {
            folding_range_provider: Some(lsp_types::FoldingRangeProviderCapability::Simple(true)),
            ..Default::default()
        },
    );
    fixture.app.world_mut().entity_mut(server).insert(transport);
    fixture.app.update();
    let calls: Vec<(String, serde_json::Value)> = captured
        .lock()
        .unwrap()
        .try_iter()
        .map(|frame| {
            (
                frame["method"].as_str().unwrap_or_default().to_string(),
                frame["params"].clone(),
            )
        })
        .collect();
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0].0, "textDocument/didOpen");
    assert_eq!(calls[0].1["textDocument"]["text"], text);
    assert_eq!(calls[1].0, "textDocument/foldingRange");
    assert!(fixture.app.world().get_entity(previous).is_err());
    assert_ne!(
        fixture.app.world().get::<DocumentBinding>(owner).unwrap().0,
        previous
    );
    assert_eq!(
        fixture.app.world().get::<ServerBinding>(owner).unwrap().0,
        server
    );
    assert_eq!(
        fixture.app.world().get::<DocumentBinding>(other).unwrap().0,
        other_document
    );
    assert_eq!(
        fs::read_to_string(fixture.roots[0].join("main.rs")).unwrap(),
        "disk text\n"
    );
}

#[test]
fn restarting_a_real_transport_opens_the_unsaved_buffer_and_preserves_another_root() {
    let mut fixture = RestartFixture::new();
    assert_eq!(
        fixture.message(0, "textDocument/didOpen", 1)["params"]["textDocument"]["text"],
        "disk text\n"
    );
    fixture.message(1, "textDocument/didOpen", 1);
    let first = fixture.views[0];
    let other = fixture.views[1];
    let server = fixture.app.world().get::<ServerBinding>(first).unwrap().0;
    let other_server = fixture.app.world().get::<ServerBinding>(other).unwrap().0;
    Edit::get_mut(fixture.app.world_mut(), first)
        .unwrap()
        .core
        .apply(crate::edit::EditCommand::ReplaceText(
            "unsaved text\n".into(),
        ));
    let revision = Edit::read(fixture.app.world(), first)
        .unwrap()
        .core
        .revision
        .content;
    fixture
        .app
        .world_mut()
        .write_message(LspDocumentChangeRequest {
            path: fixture.roots[0].join("main.rs"),
            owner: first,
            text: "unsaved text\n".into(),
            revision: Some(revision),
        });
    assert_eq!(
        fixture.message(0, "textDocument/didChange", 1)["params"]["contentChanges"][0]["text"],
        "unsaved text\n"
    );
    fixture
        .app
        .world_mut()
        .write_message(LspRestartRequest { server });
    assert_eq!(
        fixture.message(0, "textDocument/didOpen", 2)["params"]["textDocument"]["text"],
        "unsaved text\n"
    );
    assert_ne!(
        fixture.app.world().get::<ServerBinding>(first).unwrap().0,
        server
    );
    assert_eq!(
        fixture.app.world().get::<ServerBinding>(other).unwrap().0,
        other_server
    );
    assert!(fixture.app.world().get::<Transport>(other_server).is_some());
    let restarted = fixture.app.world().get::<ServerBinding>(first).unwrap().0;
    fixture
        .app
        .world_mut()
        .write_message(vmux_lsp::StopServer { server: restarted });
    for _ in 0..3 {
        fixture.app.update();
    }
    assert!(fixture.app.world().get::<Stopped>(restarted).is_some());
    assert!(fixture.app.world().get::<LspOpened>(first).is_none());
    fixture
        .app
        .world_mut()
        .entity_mut(restarted)
        .insert(StartServer);
    assert_eq!(
        fixture.message(0, "textDocument/didOpen", 3)["params"]["textDocument"]["text"],
        "unsaved text\n"
    );
    assert_eq!(
        fixture.app.world().get::<ServerBinding>(first).unwrap().0,
        restarted
    );
    assert_eq!(
        fixture.app.world().get::<ServerBinding>(other).unwrap().0,
        other_server
    );

    assert_eq!(
        fs::read_to_string(fixture.roots[0].join("main.rs")).unwrap(),
        "disk text\n"
    );
}
