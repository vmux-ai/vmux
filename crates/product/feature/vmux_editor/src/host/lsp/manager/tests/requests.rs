use super::*;
use vmux_contract::event::FileCodeActionPick;
use vmux_ecs::OperationState;
use vmux_ecs::UiEvent;

#[test]
fn deferred_folds_refuse_edits_reopen_and_server_replacement_after_response_delivery() {
    for change in 0..5 {
        let mut fixture = RequestFixture::new();
        let (request, sender) = fixture.pending();
        fixture
            .app
            .world_mut()
            .get_mut::<LspRequestOperation>(request)
            .unwrap()
            .kind = ReqKind::Folding {
            path: "/workspace/file.rs".into(),
        };
        sender
            .send(serde_json::json!({ "result": [{ "startLine": 0, "endLine": 1 }] }))
            .unwrap();
        fixture.app.update();
        assert_eq!(
            fixture.app.world().get::<OperationState>(request),
            Some(&OperationState::Succeeded)
        );
        let settings = EditorSettings::default();
        fixture.app.world_mut().entity_mut(fixture.view).insert((
            EditorKeymap(vmux_api::editor::KeymapKind::Vscode),
            crate::host::viewport::FileViewport {
                top_row: 0,
                rows: 20,
                wrap_columns: 0,
                word_wrap: settings.word_wrap,
                word_wrap_column: settings.word_wrap_column,
                scroll_revision: 0,
            },
        ));
        fixture
            .app
            .add_plugins(crate::host::viewport::ViewportPlugin)
            .add_message::<vmux_contract::ColorSchemeChanged>();
        fixture.app.world_mut().spawn(settings);
        match change {
            0 => {}
            1 => {
                crate::host::editor::Edit::get_mut(fixture.app.world_mut(), fixture.view)
                    .unwrap()
                    .core
                    .apply(crate::edit::EditCommand::InsertText("mine".into()));
            }
            2 | 3 => {
                if change == 2 {
                    fixture
                        .app
                        .world_mut()
                        .entity_mut(fixture.document)
                        .despawn();
                } else {
                    fixture.app.world_mut().entity_mut(fixture.server).despawn();
                }
                DocumentFixture::open(
                    fixture.app.world_mut(),
                    fixture.view,
                    Path::new("/workspace/file.rs"),
                    1,
                );
            }
            4 => {
                fixture.app.world_mut().entity_mut(fixture.server).insert(
                    ProbeTransport::transport(
                        fixture.replies.clone(),
                        lsp_types::ServerCapabilities::default(),
                    )
                    .0,
                );
            }
            _ => unreachable!(),
        }
        fixture.app.update();
        let expected = if change == 0 {
            vec![crate::fold::FoldRegion { start: 0, end: 1 }]
        } else {
            Vec::new()
        };
        assert_eq!(
            crate::host::editor::Edit::read(fixture.app.world(), fixture.view)
                .unwrap()
                .folds
                .regions,
            expected
        );
    }
}

#[test]
fn queued_completion_guards_recheck_buffer_and_transport_before_delivery() {
    for changed in 0..3 {
        let mut fixture = RequestFixture::new();
        let (operation, sender) = fixture.pending();
        let request = fixture
            .app
            .world()
            .get::<LspRequestOperation>(operation)
            .unwrap();
        let origin = LspOrigin {
            owner: fixture.view,
            stamp: request.stamp,
            operation: None,
        };
        fixture.app.world_mut().entity_mut(fixture.view).insert((
            crate::host::viewport::FileViewport {
                top_row: 0,
                rows: 0,
                wrap_columns: 0,
                word_wrap: Default::default(),
                word_wrap_column: 80,
                scroll_revision: 0,
            },
            vmux_git::DiffSource {
                content: "fn x() {}\n".into(),
                dirty: false,
            },
        ));
        fixture
            .app
            .add_plugins(crate::host::editing::EditExecutionPlugin);
        fixture
            .app
            .world_mut()
            .query::<&mut crate::host::editing::ClipboardHandle>()
            .single_mut(fixture.app.world_mut())
            .unwrap()
            .0 = false;

        let document = fixture
            .app
            .world()
            .get::<crate::edit::document::Revision>(fixture.view)
            .unwrap()
            .identity;
        fixture.app.world_mut().commands().queue(GuardedResponse {
            origin,
            event: crate::host::editing::document::InsertTextRequest {
                entity: fixture.view,
                document: Some(document),
                text: "delivered".into(),
            },
        });
        match changed {
            1 => {
                crate::host::editor::Edit::get_mut(fixture.app.world_mut(), fixture.view)
                    .unwrap()
                    .core
                    .apply(crate::edit::EditCommand::InsertText("mine".into()));
            }
            2 => {
                fixture.app.world_mut().entity_mut(fixture.server).insert(
                    ProbeTransport::transport(fixture.replies.clone(), Default::default()).0,
                );
            }
            _ => {}
        }
        fixture.app.world_mut().flush();
        let text = (crate::host::editor::Edit::read(fixture.app.world(), fixture.view)
            .unwrap()
            .core
            .buffer)
            .rope
            .to_string();
        assert_eq!(
            text,
            if changed == 0 {
                "deliveredfn x() {}\n"
            } else if changed == 1 {
                "minefn x() {}\n"
            } else {
                "fn x() {}\n"
            }
        );
        drop(sender);
    }
}

#[test]
fn offered_commands_are_not_sent_after_edit_reopen_or_restart() {
    for change in 0..4 {
        let mut fixture = RestartFixture::new();
        fixture.message(0, "textDocument/didOpen", 1);
        let owner = fixture.views[0];
        let path = fixture.roots[0].join("main.rs");
        let origin = {
            let mut state = bevy_ecs::system::SystemState::<(Lookup, Query<SnapshotView>)>::new(
                fixture.app.world_mut(),
            );
            let (lookup, views) = state.get_mut(fixture.app.world_mut()).unwrap();
            let row = views.get(owner).unwrap();
            let core = lookup.document(owner, &path).unwrap();
            LspOrigin {
                owner,
                stamp: RequestStamp {
                    core,
                    buffer: row.editor.core.content_version(),
                },
                operation: None,
            }
        };
        fixture
            .app
            .world_mut()
            .entity_mut(owner)
            .insert(OfferedCodeActions(
                vec![lsp_types::CodeActionOrCommand::Command(
                    lsp_types::Command {
                        title: "Fix".into(),
                        command: "fix".into(),
                        arguments: None,
                    },
                )],
                origin,
            ));
        match change {
            0 => {}
            1 => {
                crate::host::editor::Edit::get_mut(fixture.app.world_mut(), owner)
                    .unwrap()
                    .core
                    .apply(crate::edit::EditCommand::InsertText("mine".into()));
            }
            2 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(origin.stamp.core.document)
                    .despawn();
                fixture.message(0, "textDocument/didOpen", 2);
            }
            3 => {
                fixture.app.world_mut().write_message(LspRestartRequest {
                    server: origin.stamp.core.server,
                });
                fixture.message(0, "textDocument/didOpen", 2);
            }
            _ => unreachable!(),
        }
        fixture.app.world_mut().trigger(UiEvent {
            page: owner,
            payload: FileCodeActionPick { index: 0 },
        });
        if change == 0 {
            fixture.message(0, "workspace/executeCommand", 1);
        } else {
            fixture.app.update();
            let records = std::fs::read_to_string(fixture.roots[0].join("lsp-wire.jsonl")).unwrap();
            for record in records.lines() {
                let value: serde_json::Value = serde_json::from_str(record).unwrap();
                assert_ne!(value["method"], "workspace/executeCommand");
            }
        }
    }
}

#[test]
fn offered_edits_keep_their_origin_until_the_action_is_picked() {
    for change in 0..4 {
        let mut fixture = RequestFixture::new();
        let (request, sender) = fixture.pending();
        fixture
            .app
            .world_mut()
            .get_mut::<LspRequestOperation>(request)
            .unwrap()
            .kind = ReqKind::CodeAction;
        sender.send(serde_json::json!({ "result": [{ "title": "Change", "edit": { "changes": { "file:///workspace/file.rs": [] } } }] })).unwrap();
        fixture.app.update();
        assert!(
            fixture
                .app
                .world()
                .get::<OfferedCodeActions>(fixture.view)
                .is_some()
        );
        match change {
            0 => {}
            1 => {
                crate::host::editor::Edit::get_mut(fixture.app.world_mut(), fixture.view)
                    .unwrap()
                    .core
                    .apply(crate::edit::EditCommand::InsertText("mine".into()));
            }
            2 => {
                fixture
                    .app
                    .world_mut()
                    .entity_mut(fixture.document)
                    .despawn();
                let document = fixture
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
                    .insert(DocumentBinding::new(document));
            }
            3 => {
                fixture.app.world_mut().entity_mut(fixture.server).despawn();
            }
            _ => unreachable!(),
        }
        fixture.app.world_mut().trigger(UiEvent {
            page: fixture.view,
            payload: FileCodeActionPick { index: 0 },
        });
        fixture.app.update();
        let edits = fixture
            .app
            .world_mut()
            .resource_mut::<Messages<LspRequestedEdit>>()
            .drain()
            .collect::<Vec<_>>();
        assert_eq!(edits.len(), usize::from(change == 0));
        assert!(
            fixture
                .app
                .world()
                .get::<OfferedCodeActions>(fixture.view)
                .is_none()
        );
    }
}

#[test]
fn response_envelopes_project_folds_code_actions_and_workspace_edits() {
    for output in 0..4 {
        let mut fixture = RequestFixture::new();
        let (request, sender) = fixture.pending();
        let path = PathBuf::from("/workspace/file.rs");
        let root = PathBuf::from("/workspace");
        let (kind, payload) = match output {
            0 => (
                ReqKind::Folding { path: path.clone() },
                serde_json::json!([{ "startLine": 2, "endLine": 7 }]),
            ),
            1 => (
                ReqKind::CodeAction,
                serde_json::json!([{ "title": "Apply fix", "command": "fix" }]),
            ),
            2 => (
                ReqKind::Rename { root: root.clone() },
                serde_json::json!({ "changes": { "file:///workspace/file.rs": [{ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 3 } }, "newText": "replacement" }] } }),
            ),
            3 => (
                ReqKind::Formatting {
                    path: path.clone(),
                    root: root.clone(),
                },
                serde_json::json!([{ "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 0, "character": 3 } }, "newText": "replacement" }]),
            ),
            _ => unreachable!(),
        };
        fixture
            .app
            .world_mut()
            .get_mut::<LspRequestOperation>(request)
            .unwrap()
            .kind = kind;
        sender
            .send(serde_json::json!({ "jsonrpc": "2.0", "id": 1, "result": payload }))
            .unwrap();
        fixture.app.update();
        match output {
            0 => {
                let folds = fixture
                    .app
                    .world_mut()
                    .resource_mut::<Messages<LspFolds>>()
                    .drain()
                    .collect::<Vec<_>>();
                assert_eq!(folds.len(), 1);
                assert_eq!(folds[0].entity, fixture.view);
                assert_eq!(
                    folds[0].regions,
                    vec![crate::fold::FoldRegion { start: 2, end: 7 }]
                );
            }
            1 => {
                let actions = &fixture
                    .app
                    .world()
                    .get::<OfferedCodeActions>(fixture.view)
                    .unwrap()
                    .0;
                assert_eq!(actions.len(), 1);
                let lsp_types::CodeActionOrCommand::Command(command) = &actions[0] else {
                    panic!("a command action")
                };
                assert_eq!(command.command, "fix");
            }
            2 => {
                let edits = fixture
                    .app
                    .world_mut()
                    .resource_mut::<Messages<LspRequestedEdit>>()
                    .drain()
                    .collect::<Vec<_>>();
                assert_eq!(edits.len(), 1);
                assert_eq!(edits[0].entity, fixture.view);
                assert_eq!(edits[0].root, root);
                let edit = edits[0].result.as_ref().unwrap();
                assert_eq!(edit.changes.as_ref().unwrap().len(), 1);
                for (uri, changes) in edit.changes.as_ref().unwrap() {
                    assert_eq!(uri.as_str(), "file:///workspace/file.rs");
                    assert_eq!(changes[0].new_text, "replacement");
                }
            }
            3 => {
                let edits = fixture
                    .app
                    .world_mut()
                    .resource_mut::<Messages<LspRequestedEdit>>()
                    .drain()
                    .collect::<Vec<_>>();
                assert_eq!(edits.len(), 1);
                assert_eq!(edits[0].entity, fixture.view);
                assert_eq!(edits[0].root, root);
                let edit = edits[0].result.as_ref().unwrap();
                let Some(lsp_types::DocumentChanges::Edits(docs)) = &edit.document_changes else {
                    panic!("expected document_changes edits");
                };
                assert_eq!(docs.len(), 1);
                assert_eq!(
                    docs[0].text_document.uri.as_str(),
                    "file:///workspace/file.rs"
                );
                let lsp_types::OneOf::Left(text_edit) = &docs[0].edits[0] else {
                    panic!("expected plain text edit");
                };
                assert_eq!(text_edit.new_text, "replacement");
            }
            _ => unreachable!(),
        }
    }
}
