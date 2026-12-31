use std::collections::HashSet;
use std::time::Duration;

use super::*;
use crate::host::editor::{Edit, EditorBundle};
use vmux_contract::event::{DiagSeverity, FileDiagnostic};
use vmux_ecs::OperationState;
use vmux_lsp::lsp_types::{self, HoverContents, MarkedString};

#[test]
fn replacing_a_transport_clears_only_its_retained_diagnostics() {
    let mut fixture = DiagnosticFixture::new();
    let document = DocumentFixture {
        server: fixture.servers[0],
        document: fixture.documents[0],
    };
    fixture.publish(0, Some(1), "retained old transport");
    fixture.publish(1, Some(1), "other root");
    assert_eq!(fixture.message(0), Some("retained old transport"));
    fixture.queue(0, Some(1), "queued old transport");
    document.replace_transport(fixture.app.world_mut());
    fixture.app.update();
    assert_eq!(fixture.message(0), None);
    assert_eq!(fixture.message(1), Some("other root"));
    assert!(fixture.app.world().get_entity(document.document).is_err());
    let owner = fixture.views[0];
    let path = fixture
        .app
        .world()
        .get::<FileView>(owner)
        .unwrap()
        .path
        .clone();
    let text = (Edit::read(fixture.app.world(), owner).unwrap().core.buffer)
        .rope
        .to_string();
    let transport = fixture
        .app
        .world()
        .get::<Transport>(document.server)
        .unwrap();
    let uri = LspFileUri::try_from(path.as_path()).unwrap().0;
    let _ = vmux_lsp::WireNotificationSent::from((
        &**transport,
        uri.as_str(),
        "rust",
        1,
        text.as_str(),
    ));
    let reopened = fixture
        .app
        .world_mut()
        .spawn((
            OpenDoc { version: 1 },
            DocumentPath(path),
            ChildOf(document.server),
        ))
        .id();
    fixture.documents[0] = reopened;
    fixture
        .app
        .world_mut()
        .entity_mut(owner)
        .insert(DocumentBinding(reopened));
    fixture.publish(0, Some(1), "replacement transport");
    assert_eq!(fixture.message(0), Some("replacement transport"));
}

#[test]
fn versioned_diagnostics_stay_with_their_server_and_current_document() {
    let mut fixture = DiagnosticFixture::new();
    fixture.publish(0, Some(1), "one");
    assert_eq!(fixture.message(0), Some("one"));
    assert_eq!(fixture.message(1), None);
    fixture.publish(1, Some(1), "two");
    assert_eq!(fixture.message(0), Some("one"));
    assert_eq!(fixture.message(1), Some("two"));
    fixture
        .app
        .world_mut()
        .get_mut::<OpenDoc>(fixture.documents[0])
        .unwrap()
        .version = 2;
    fixture.publish(0, Some(1), "stale");
    assert_eq!(fixture.message(0), None);
    fixture.publish(0, Some(2), "fresh");
    assert_eq!(fixture.message(0), Some("fresh"));
    fixture.publish(0, None, "unversioned");
    assert_eq!(fixture.message(0), Some("unversioned"));
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.documents[0])
        .despawn();
    fixture.publish(0, Some(2), "closed");
    assert_eq!(fixture.message(0), None);
    assert_eq!(fixture.message(1), Some("two"));
}

#[test]
fn restarting_a_server_refuses_queued_diagnostics_and_preserves_other_roots() {
    let mut fixture = DiagnosticFixture::new();
    fixture.publish(0, Some(1), "one");
    fixture.publish(1, Some(1), "two");
    fixture.app.world_mut().write_message(LspRestartRequest {
        server: fixture.servers[0],
    });
    fixture.publish(0, Some(1), "queued before restart");
    assert_eq!(fixture.message(0), None);
    assert_eq!(fixture.message(1), Some("two"));
    assert!(
        fixture
            .app
            .world()
            .get_entity(fixture.documents[0])
            .is_err()
    );
    assert!(fixture.app.world().get_entity(fixture.documents[1]).is_ok());
}

#[test]
fn invalidated_request_cleanup_preserves_terminal_operation_states() {
    for state in [
        OperationState::Succeeded,
        OperationState::Failed,
        OperationState::Canceled,
    ] {
        let mut fixture = RequestFixture::new();
        let request = fixture.accept();
        fixture
            .app
            .world_mut()
            .entity_mut(request)
            .insert(state.clone());
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.document)
            .despawn();
        fixture.app.update();
        assert_eq!(
            fixture.app.world().get::<OperationState>(request),
            Some(&state)
        );
        assert!(
            fixture
                .app
                .world()
                .get::<LspRequestOperation>(request)
                .is_none()
        );
        assert!(
            fixture
                .app
                .world_mut()
                .resource_mut::<Messages<LspGoto>>()
                .drain()
                .next()
                .is_none()
        );
    }
}

#[test]
fn restarting_one_server_cancels_its_work_without_disturbing_another_server() {
    let mut fixture = RequestFixture::new();
    let request = fixture.accept();
    let root = fixture
        .app
        .world()
        .get::<ChildOf>(fixture.server)
        .unwrap()
        .parent();
    let mut key = fixture.key.clone();
    key.arguments = vec!["other".into()];
    let other_server = fixture
        .app
        .world_mut()
        .spawn((Server, key.clone(), ChildOf(root)))
        .id();
    let other_document = fixture
        .app
        .world_mut()
        .spawn((
            DocumentPath("/workspace/other.rs".into()),
            OpenDoc { version: 1 },
            ChildOf(other_server),
        ))
        .id();
    let other_view = fixture
        .app
        .world_mut()
        .spawn((
            DocumentBinding(other_document),
            ServerBinding(other_server),
            LspOpened,
        ))
        .id();
    fixture.app.world_mut().write_message(LspRestartRequest {
        server: fixture.server,
    });
    fixture.app.update();
    assert_eq!(
        fixture.app.world().get::<OperationState>(request),
        Some(&OperationState::Canceled)
    );
    assert!(fixture.app.world().get_entity(fixture.server).is_err());
    assert!(fixture.app.world().get_entity(fixture.document).is_err());
    assert!(
        fixture
            .app
            .world()
            .get::<DocumentBinding>(fixture.view)
            .is_none()
    );
    assert!(fixture.app.world().get_entity(other_server).is_ok());
    assert!(fixture.app.world().get_entity(other_document).is_ok());
    assert_eq!(
        fixture
            .app
            .world()
            .get::<DocumentBinding>(other_view)
            .unwrap()
            .0,
        other_document
    );
    assert!(fixture.app.world().get::<LspOpened>(other_view).is_some());
}

#[test]
fn request_timeout_channel_failure_and_rpc_error_leave_observable_failures() {
    for failure in 0..3 {
        let mut fixture = RequestFixture::new();
        let (request, sender) = fixture.pending();
        match failure {
            0 => {
                let world = fixture.app.world_mut();
                world
                    .query::<&mut vmux_lsp::RequestPolicy>()
                    .single_mut(world)
                    .unwrap()
                    .timeout = Duration::ZERO;
            }
            1 => {
                drop(sender);
            }
            2 => {
                sender.send(serde_json::json!({ "error": { "code": -32603, "message": "server refused" } })).unwrap();
            }
            _ => unreachable!(),
        }
        fixture.app.update();
        assert_eq!(
            fixture.app.world().get::<OperationState>(request),
            Some(&OperationState::Failed)
        );
        assert!(
            fixture
                .app
                .world()
                .get::<vmux_ecs::OperationError>(request)
                .is_some()
        );
        assert!(
            fixture
                .app
                .world()
                .get::<LspRequestOperation>(request)
                .is_none()
        );
        assert!(
            fixture
                .app
                .world_mut()
                .resource_mut::<Messages<LspGoto>>()
                .drain()
                .next()
                .is_none()
        );
    }
}

#[test]
fn request_results_only_reach_the_current_document_server_and_view_binding() {
    for change in 0..6 {
        let mut fixture = RequestFixture::new();
        let request = fixture.accept();
        match change {
            0 => {}
            1 => {
                fixture
                    .app
                    .world_mut()
                    .get_mut::<OpenDoc>(fixture.document)
                    .unwrap()
                    .version = 2;
            }
            2 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.document)
                    .despawn();
            }
            3 => {
                let replacement = fixture
                    .app
                    .world_mut()
                    .spawn((
                        DocumentPath("/workspace/file.rs".into()),
                        OpenDoc { version: 1 },
                        ChildOf(fixture.server),
                    ))
                    .id();
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.view)
                    .insert(DocumentBinding(replacement));
            }
            4 => {
                fixture.app.world_mut().entity_mut(fixture.server).despawn();
                fixture.app.world_mut().spawn((Server, fixture.key.clone()));
            }
            5 => {
                Edit::get_mut(fixture.app.world_mut(), fixture.view)
                    .unwrap()
                    .core
                    .apply(crate::edit::EditCommand::InsertText("unsent".into()));
            }
            _ => unreachable!(),
        }
        fixture.app.update();
        let replies: Vec<_> = fixture
            .app
            .world_mut()
            .resource_mut::<Messages<LspGoto>>()
            .drain()
            .collect();
        assert!(
            fixture
                .app
                .world()
                .get::<LspRequestOperation>(request)
                .is_none()
        );
        assert_eq!(
            fixture.app.world().get::<OperationState>(request),
            Some(if change == 0 {
                &OperationState::Succeeded
            } else {
                &OperationState::Canceled
            })
        );
        if change == 0 {
            assert_eq!(replies.len(), 1);
            assert_eq!(replies[0].entity, fixture.view);
            assert_eq!(replies[0].path, PathBuf::from("/workspace/target.rs"));
            assert_eq!(replies[0].line, 3);
        } else {
            assert!(replies.is_empty());
        }
    }
}

#[test]
fn a_language_string_hover_survives_as_a_highlighted_code_block() {
    let contents = HoverContents::Scalar(MarkedString::LanguageString(lsp_types::LanguageString {
        language: "rust".into(),
        value: "fn build(self) -> StartHeroProps".into(),
    }));
    let markdown = offers::HoverContentsText::from(contents).0;
    let blocks = Vec::from(offers::HoverMarkdown {
        text: &markdown,
        dark: true,
    });

    let [block] = blocks.as_slice() else {
        panic!("one block, got {}", blocks.len());
    };
    assert!(block.code, "a language string is code, not prose");
    let colours: HashSet<_> = block
        .lines
        .iter()
        .flat_map(|line| line.spans.iter().map(|span| span.fg))
        .collect();
    assert!(
        colours.len() > 1,
        "`fn` and the identifier should not come back the same colour"
    );
}

#[test]
fn ascii_columns_pass_through() {
    let lines = vec![DiagnosticFixture::fline(0, "let x = 1;")];
    let out =
        super::reporting::LspDiagnosticsMapper(&[DiagnosticFixture::diag(0, 4, 0, 5, 1, "unused")])
            .map_lines(&lines);
    assert_eq!(out[0].start_col, 4);
    assert_eq!(out[0].end_col, 5);
    assert_eq!(out[0].severity, DiagSeverity::Error);
}

#[test]
fn parses_folding_ranges() {
    let v = serde_json::json!([
        { "startLine": 0, "endLine": 3 },
        { "startLine": 1, "endLine": 1 },
    ]);
    let regs = Vec::from(super::lines::LspFoldsParser(&v));
    assert_eq!(regs, vec![crate::fold::FoldRegion { start: 0, end: 3 }]);
}

#[test]
fn utf16_emoji_maps_to_char_index() {
    let lines = vec![DiagnosticFixture::fline(0, "😀ab")];
    let line = LspLine::from("😀ab".to_string());
    assert_eq!(line.char_col(2), 1);
    assert_eq!(line.char_col(3), 2);
    let out =
        super::reporting::LspDiagnosticsMapper(&[DiagnosticFixture::diag(0, 2, 0, 3, 2, "warn")])
            .map_lines(&lines);
    assert_eq!(out[0].start_col, 1);
    assert_eq!(out[0].end_col, 2);
    assert_eq!(out[0].severity, DiagSeverity::Warning);
}

#[test]
fn out_of_range_columns_clamp() {
    let lines = vec![DiagnosticFixture::fline(0, "ab")];
    let out =
        super::reporting::LspDiagnosticsMapper(&[DiagnosticFixture::diag(0, 99, 0, 99, 1, "x")])
            .map_lines(&lines);
    assert_eq!(out[0].start_col, 2);
    assert_eq!(out[0].end_col, 2);
}

#[test]
fn multiline_range_underlines_first_line_to_eol() {
    let lines = vec![
        DiagnosticFixture::fline(0, "abcdef"),
        DiagnosticFixture::fline(1, "ghi"),
    ];
    let out =
        super::reporting::LspDiagnosticsMapper(&[DiagnosticFixture::diag(0, 2, 1, 1, 1, "multi")])
            .map_lines(&lines);
    assert_eq!(out[0].line, 0);
    assert_eq!(out[0].start_col, 2);
    assert_eq!(out[0].end_col, 6);
}

#[test]
fn drain_empties_outbox() {
    let mut app = App::new();
    let vmux_lsp::DiagnosticsChannel {
        sender: outbox,
        inbox,
    } = vmux_lsp::DiagnosticsChannel::default();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    let entity = app.world_mut().spawn(inbox).id();
    let _ = vmux_lsp::DiagnosticsSent::from((
        &outbox,
        PathDiagnostics {
            path: PathBuf::from("/x.rs"),
            diagnostics: vec![],
            version: None,
            server: None,
            transport: None,
        },
    ));
    app.add_systems(Update, |inbox: Single<&LspDiagnosticsInbox>| {
        let _ = inbox.0.drain();
    });
    app.update();
    assert!(
        app.world()
            .get::<LspDiagnosticsInbox>(entity)
            .unwrap()
            .0
            .drain()
            .is_empty()
    );
}

#[test]
fn char_utf16_roundtrip_surrogate_pair() {
    let text = "a😀b";
    let line = LspLine::from(text.to_string());
    assert_eq!(line.utf16_col(0), 0);
    assert_eq!(line.utf16_col(1), 1);
    assert_eq!(line.utf16_col(2), 3);
    assert_eq!(line.utf16_col(3), 4);
    assert_eq!(line.char_col(3), 2);
}

#[test]
fn diagnostics_map_through_editor() {
    let path = PathBuf::from("/tmp/vmux_lsp_editor.rs");
    let mut app = App::new();
    let vmux_lsp::DiagnosticsChannel {
        sender: outbox,
        inbox,
    } = vmux_lsp::DiagnosticsChannel::default();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_test::TestCorePlugins,
        vmux_lsp::LspPlugin,
        DiagnosticsPlugin,
    ))
    .insert_non_send(Browsers::default());
    app.world_mut().spawn(inbox);
    let (_, lint_rx) = ChannelSender::unbounded();
    app.world_mut()
        .spawn(crate::lsp::LintDiagnosticsInbox(lint_rx.0));
    let root = app
        .world_mut()
        .spawn((WorkspaceRoot, vmux_ecs::Cwd("/tmp".into())))
        .id();
    let transport = ProbeTransport::transport(Default::default(), Default::default()).0;
    let identity = transport.identity;
    let server = app
        .world_mut()
        .spawn((
            Server,
            ServerKey {
                root: "/tmp".into(),
                command: "test-server".into(),
                ..Default::default()
            },
            transport,
            ChildOf(root),
        ))
        .id();
    let document = app
        .world_mut()
        .spawn((
            DocumentPath(path.clone()),
            OpenDoc { version: 1 },
            ChildOf(server),
        ))
        .id();

    let core = crate::edit::Document::from((
        path.clone(),
        "Rust".into(),
        "fn a() {}\nlet x = 1;\n",
        EditMode::Insert,
    ));
    let hl = HighlightCache::from(path.as_path());
    let entity = app
        .world_mut()
        .spawn((
            FileView { path: path.clone() },
            EditorBundle::from((core, hl, crate::fold::FoldState::default())),
            DocumentBinding(document),
            ServerBinding(server),
        ))
        .id();

    let diag = lsp_types::Diagnostic {
        range: lsp_types::Range {
            start: lsp_types::Position {
                line: 1,
                character: 4,
            },
            end: lsp_types::Position {
                line: 1,
                character: 5,
            },
        },
        message: "boom".into(),
        ..Default::default()
    };
    let scoped = LspDiagnosticsSender {
        server: Some(server),
        transport: Some(identity),
        ..outbox
    };
    let _ = vmux_lsp::DiagnosticsSent::from((
        &scoped,
        PathDiagnostics {
            path: path.clone(),
            diagnostics: vec![diag],
            version: None,
            server: None,
            transport: None,
        },
    ));
    app.update();

    let mapped = &app
        .world()
        .get::<LspDiagnostics>(entity)
        .expect("diagnostics mapped for Editor entity")
        .mapped;
    assert_eq!(mapped.len(), 1);
    assert_eq!(mapped[0].line, 1);
    assert_eq!(mapped[0].start_col, 4);
}

#[test]
fn lint_diagnostics_sender_wakes_loop_and_drains_into_view() {
    let tmp = vmux_test::TempDir::new("vmux-ed-lint").unwrap();
    let path = tmp.write_file("sample.py", "import os\n").unwrap();
    let mut app = App::new();
    let vmux_lsp::DiagnosticsChannel { inbox, .. } = vmux_lsp::DiagnosticsChannel::default();
    let (lint_tx, lint_rx) = ChannelSender::unbounded();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_test::TestCorePlugins,
        vmux_lsp::LspPlugin,
        DiagnosticsPlugin,
    ))
    .insert_non_send(Browsers::default());
    app.world_mut().spawn(inbox);
    app.world_mut()
        .spawn(crate::lsp::LintDiagnosticsInbox(lint_rx.0));
    let view = app.world_mut().spawn(FileView { path: path.clone() }).id();

    let (wake, wakes) = vmux_test::JobWake::channel(4);
    let diag = FileDiagnostic {
        line: 0,
        start_col: 0,
        end_col: 6,
        severity: DiagSeverity::Warning,
        message: "F401: unused".into(),
        source: Some("ruff".into()),
    };
    if LintDiagnosticsSender(lint_tx)
        .0
        .send((path, vec![diag.clone()]))
        .is_ok()
    {
        wake.0.wake_by_ref();
    }
    assert_eq!(wakes.try_iter().count(), 1);

    app.update();
    let drained = app
        .world()
        .get::<LintDiagnostics>(view)
        .expect("lint diagnostics drained onto view");
    assert_eq!(drained.0, vec![diag]);
}
