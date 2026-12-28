use crate::edit::EditCommand;
use std::path::Path;
use vmux_cef::prelude::Browsers;

use super::*;
use crate::FileView;
use crate::edit::EditMode;
use crate::edit::highlight_cache::HighlightCache;
use crate::host::editing::ClipboardHandle;
use crate::host::keymap::EditorKeymap;
use crate::host::viewport::FileViewport;

struct ApplyEdit {
    app: App,
    views: Vec<Entity>,
    sent: crossbeam_channel::Receiver<serde_json::Value>,
}

impl ApplyEdit {
    const BEFORE: &'static str = "one two three\n";

    fn renamed(path: &Path, panes: usize) -> Self {
        let (mut app, views) = Self::bare(path, panes);
        app.world_mut()
            .write_message(crate::lsp::manager::LspRequestedEdit {
                entity: views[0],
                root: path.parent().unwrap_or(path).to_path_buf(),
                result: Ok(Self::renaming(path)),
                origin: None,
            });
        let (_outgoing, sent) = crossbeam_channel::unbounded();
        Self { app, views, sent }
    }

    fn with_edit(path: &Path, panes: usize) -> Self {
        Self::with_workspace_edit(path, panes, Self::renaming(path))
    }

    fn with_workspace_edit(path: &Path, panes: usize, edit: lsp_types::WorkspaceEdit) -> Self {
        let (mut app, views) = Self::bare(path, panes);
        let (outgoing, sent) = crossbeam_channel::unbounded();
        let inputs = {
            let world = app.world_mut();
            let mut senders = world.query::<&crate::lsp::server_request::ServerInputSender>();
            senders.single(world).unwrap().clone()
        };
        inputs
            .apply_edits
            .send(crate::lsp::server_request::ApplyEditInput {
                reply: crate::lsp::server_request::ReplyHandle::new(
                    crate::lsp::wire::RequestId::Number(1000),
                    outgoing,
                ),
                root: path.parent().unwrap_or(path).to_path_buf(),
                server: None,
                transport: None,
                params: lsp_types::ApplyWorkspaceEditParams { label: None, edit },
            })
            .unwrap();
        Self { app, views, sent }
    }

    fn bare(path: &Path, panes: usize) -> (App, Vec<Entity>) {
        let mut app = App::new();
        app.add_plugins((
            (
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                vmux_test::TestCorePlugins,
            ),
            crate::lsp::server_request::ServerRequestPlugin,
            super::super::editing::EditExecutionPlugin,
            WorkspaceEditPlugin,
        ));
        app.world_mut()
            .query::<&mut ClipboardHandle>()
            .single_mut(app.world_mut())
            .unwrap()
            .0 = false;
        app.world_mut().insert_non_send(Browsers::default());

        let mut views = Vec::new();
        for _ in 0..panes {
            let core = crate::edit::Document::new(
                path.to_path_buf(),
                "Rust".into(),
                Self::BEFORE,
                EditMode::Normal,
            );
            views.push(
                app.world_mut()
                    .spawn((
                        FileView {
                            path: path.to_path_buf(),
                        },
                        crate::host::editor::EditorBundle::new(
                            core,
                            HighlightCache::new(path),
                            crate::fold::FoldState::default(),
                        ),
                        EditorKeymap(vmux_api::editor::KeymapKind::Vscode),
                        FileViewport {
                            top_row: 0,
                            rows: 0,
                            wrap_columns: 0,
                            word_wrap: vmux_api::editor::WordWrap::default(),
                            word_wrap_column: 80,
                            scroll_revision: 0,
                        },
                        vmux_git::DiffSource {
                            content: Self::BEFORE.to_string(),
                            dirty: false,
                        },
                    ))
                    .id(),
            );
        }

        app.update();

        (app, views)
    }

    #[allow(clippy::mutable_key_type)]
    fn renaming(path: &Path) -> lsp_types::WorkspaceEdit {
        let edit = |start: u32, end: u32, text: &str| lsp_types::TextEdit {
            range: lsp_types::Range {
                start: lsp_types::Position {
                    line: 0,
                    character: start,
                },
                end: lsp_types::Position {
                    line: 0,
                    character: end,
                },
            },
            new_text: text.to_string(),
        };
        let uri: lsp_types::Uri = format!("file://{}", path.display()).parse().unwrap();
        let mut changes = std::collections::HashMap::new();
        changes.insert(uri, vec![edit(8, 13, "3"), edit(0, 3, "1")]);
        lsp_types::WorkspaceEdit {
            changes: Some(changes),
            ..Default::default()
        }
    }

    fn text(&self, entity: Entity) -> String {
        (crate::host::editor::Edit::read(self.app.world(), entity)
            .unwrap()
            .core
            .buffer)
            .rope
            .to_string()
    }

    fn undo(&mut self, entity: Entity) {
        crate::host::editor::Edit::get_mut(self.app.world_mut(), entity)
            .unwrap()
            .core
            .apply(EditCommand::Undo);
    }
}

#[test]
#[cfg(unix)]
fn a_versioned_edit_resolves_the_open_document_through_its_file_alias() {
    let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
    let path = temp.path().join("main.rs");
    let alias = temp.path().join("alias.rs");
    std::fs::write(&path, ApplyEdit::BEFORE).unwrap();
    std::os::unix::fs::symlink(&path, &alias).unwrap();
    let request = lsp_types::WorkspaceEdit {
        document_changes: Some(lsp_types::DocumentChanges::Edits(vec![
            lsp_types::TextDocumentEdit {
                text_document: lsp_types::OptionalVersionedTextDocumentIdentifier {
                    uri: url::Url::from_file_path(&path)
                        .unwrap()
                        .as_str()
                        .parse()
                        .unwrap(),
                    version: Some(1),
                },
                edits: vec![lsp_types::OneOf::Left(lsp_types::TextEdit {
                    range: lsp_types::Range {
                        start: lsp_types::Position::new(0, 0),
                        end: lsp_types::Position::new(0, 3),
                    },
                    new_text: "replacement".into(),
                })],
            },
        ])),
        ..Default::default()
    };
    let mut edit = ApplyEdit::with_workspace_edit(&alias, 1, request);
    crate::lsp::manager::DocumentFixture::open(edit.app.world_mut(), edit.views[0], &alias, 1);
    edit.app.update();
    assert_eq!(edit.sent.try_recv().unwrap()["result"]["applied"], true);
    assert_eq!(edit.text(edit.views[0]), "replacement two three\n");
    assert_eq!(std::fs::read_to_string(&path).unwrap(), ApplyEdit::BEFORE);
}

#[test]
fn an_ambiguous_open_document_version_refuses_the_whole_edit() {
    let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
    let path = temp.path().join("main.rs");
    std::fs::write(&path, ApplyEdit::BEFORE).unwrap();
    let request = lsp_types::WorkspaceEdit {
        document_changes: Some(lsp_types::DocumentChanges::Edits(vec![
            lsp_types::TextDocumentEdit {
                text_document: lsp_types::OptionalVersionedTextDocumentIdentifier {
                    uri: url::Url::from_file_path(&path)
                        .unwrap()
                        .as_str()
                        .parse()
                        .unwrap(),
                    version: Some(1),
                },
                edits: vec![lsp_types::OneOf::Left(lsp_types::TextEdit {
                    range: lsp_types::Range {
                        start: lsp_types::Position::new(0, 0),
                        end: lsp_types::Position::new(0, 3),
                    },
                    new_text: "replacement".into(),
                })],
            },
        ])),
        ..Default::default()
    };
    let mut edit = ApplyEdit::with_workspace_edit(&path, 2, request);
    for view in &edit.views {
        crate::lsp::manager::DocumentFixture::open(edit.app.world_mut(), *view, &path, 2);
    }
    edit.app.update();
    assert_eq!(edit.sent.try_recv().unwrap()["result"]["applied"], false);
    for view in edit.views.clone() {
        assert_eq!(edit.text(view), ApplyEdit::BEFORE);
    }
    assert_eq!(std::fs::read_to_string(&path).unwrap(), ApplyEdit::BEFORE);
}

#[test]
fn unversioned_multi_document_edits_preserve_changes_to_affected_buffers() {
    for mode in 0..5 {
        let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
        let source = temp.path().join("source.rs");
        let target = temp.path().join("target.rs");
        std::fs::write(&source, ApplyEdit::BEFORE).unwrap();
        std::fs::write(&target, "abc\n").unwrap();
        let (app, views) = ApplyEdit::bare(&source, 2);
        let (_outgoing, sent) = crossbeam_channel::unbounded();
        let mut fixture = ApplyEdit { app, views, sent };
        let owner = fixture.views[0];
        let affected = fixture.views[1];
        fixture.app.world_mut().entity_mut(affected).insert((
            FileView {
                path: target.clone(),
            },
            crate::host::editor::EditorBundle::new(
                crate::edit::Document::new(
                    target.clone(),
                    "Rust".into(),
                    "abc\n",
                    EditMode::Normal,
                ),
                HighlightCache::new(&target),
                crate::fold::FoldState::default(),
            ),
        ));
        let first =
            crate::lsp::manager::DocumentFixture::open(fixture.app.world_mut(), owner, &source, 1);
        let second = crate::lsp::manager::DocumentFixture::open(
            fixture.app.world_mut(),
            affected,
            &target,
            1,
        );
        if mode >= 2 {
            crate::host::editor::Edit::get_mut(fixture.app.world_mut(), affected)
                .unwrap()
                .core
                .apply(EditCommand::InsertText("X".into()));
        }
        if mode == 4 {
            second.synced_to(fixture.app.world_mut(), affected, &first);
        }
        let origin = first.origin(fixture.app.world_mut(), owner, &source);
        if mode == 1 {
            crate::host::editor::Edit::get_mut(fixture.app.world_mut(), affected)
                .unwrap()
                .core
                .apply(EditCommand::InsertText("X".into()));
            fixture
                .app
                .world_mut()
                .get_mut::<crate::lsp::OpenDoc>(second.document)
                .unwrap()
                .version = 2;
        }
        if mode == 3 {
            std::fs::write(&target, "Xabc\n").unwrap();
            crate::host::editor::Edit::get_mut(fixture.app.world_mut(), affected)
                .unwrap()
                .core
                .mark_saved();
        }
        let edit = lsp_types::WorkspaceEdit {
            document_changes: Some(lsp_types::DocumentChanges::Edits(vec![
                lsp_types::TextDocumentEdit {
                    text_document: lsp_types::OptionalVersionedTextDocumentIdentifier {
                        uri: url::Url::from_file_path(&target)
                            .unwrap()
                            .as_str()
                            .parse()
                            .unwrap(),
                        version: None,
                    },
                    edits: vec![lsp_types::OneOf::Left(lsp_types::TextEdit {
                        range: lsp_types::Range {
                            start: lsp_types::Position::new(0, u32::from(mode == 4)),
                            end: lsp_types::Position::new(0, if mode == 4 { 4 } else { 3 }),
                        },
                        new_text: "ABC".into(),
                    })],
                },
            ])),
            ..Default::default()
        };
        fixture
            .app
            .world_mut()
            .write_message(crate::lsp::manager::LspRequestedEdit {
                entity: owner,
                root: temp.path().into(),
                result: Ok(edit),
                origin: Some(origin),
            });
        fixture.app.update();
        assert_eq!(
            fixture.text(affected),
            match mode {
                0 => "ABC\n",
                4 => "XABC\n",
                _ => "Xabc\n",
            }
        );
        assert_eq!(fixture.text(owner), ApplyEdit::BEFORE);
        assert_eq!(
            std::fs::read_to_string(&target).unwrap(),
            if mode == 3 { "Xabc\n" } else { "abc\n" }
        );
    }
}

#[test]
fn server_edits_and_replies_refuse_replaced_transports_on_the_same_entity() {
    for replaced in [false, true] {
        let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
        let path = temp.path().join("main.rs");
        std::fs::write(&path, ApplyEdit::BEFORE).unwrap();
        let (mut app, views) = ApplyEdit::bare(&path, 1);
        let fixture =
            crate::lsp::manager::DocumentFixture::open(app.world_mut(), views[0], &path, 1);
        let identity = fixture.replace_transport(app.world_mut());
        let (outgoing, sent) = crossbeam_channel::unbounded();
        let inputs = {
            let world = app.world_mut();
            let mut senders = world.query::<&crate::lsp::server_request::ServerInputSender>();
            senders.single(world).unwrap().clone()
        };
        inputs
            .apply_edits
            .send(crate::lsp::server_request::ApplyEditInput {
                reply: crate::lsp::server_request::ReplyHandle::new(
                    crate::lsp::wire::RequestId::Number(1000),
                    outgoing,
                ),
                root: temp.path().into(),
                server: Some(fixture.server),
                transport: Some(identity),
                params: lsp_types::ApplyWorkspaceEditParams {
                    label: None,
                    edit: ApplyEdit::renaming(&path),
                },
            })
            .unwrap();
        if replaced {
            fixture.replace_transport(app.world_mut());
        }
        let mut edit = ApplyEdit { app, views, sent };
        edit.app.update();
        assert_eq!(
            edit.text(edit.views[0]),
            if replaced {
                ApplyEdit::BEFORE
            } else {
                "1 two 3\n"
            }
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), ApplyEdit::BEFORE);
        let reply = edit.sent.try_recv().unwrap();
        if replaced {
            assert_eq!(reply["error"]["code"], -32800);
        } else {
            assert_eq!(reply["result"]["applied"], true);
        }
    }
}

#[test]
fn queued_edits_refuse_changed_buffers_rebindings_and_server_replacement() {
    for change in 0..6 {
        let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
        let path = temp.path().join("main.rs");
        std::fs::write(&path, ApplyEdit::BEFORE).unwrap();
        let (app, views) = ApplyEdit::bare(&path, 1);
        let (_outgoing, sent) = crossbeam_channel::unbounded();
        let mut edit = ApplyEdit { app, views, sent };
        let view = edit.views[0];
        let fixture =
            crate::lsp::manager::DocumentFixture::open(edit.app.world_mut(), view, &path, 1);
        let origin = fixture.origin(edit.app.world_mut(), view, &path);
        edit.app
            .world_mut()
            .write_message(crate::lsp::manager::LspRequestedEdit {
                entity: view,
                root: temp.path().into(),
                result: Ok(ApplyEdit::renaming(&path)),
                origin: Some(origin),
            });
        match change {
            0 => {}
            1 | 2 => {
                crate::host::editor::Edit::get_mut(edit.app.world_mut(), view)
                    .unwrap()
                    .core
                    .apply(EditCommand::InsertText("MINE ".into()));
                if change == 2 {
                    edit.undo(view);
                }
            }
            3 => {
                edit.app.world_mut().entity_mut(fixture.document).despawn();
                crate::lsp::manager::DocumentFixture::open(edit.app.world_mut(), view, &path, 1);
            }
            4 => {
                edit.app.world_mut().entity_mut(fixture.server).despawn();
                crate::lsp::manager::DocumentFixture::open(edit.app.world_mut(), view, &path, 1);
            }
            5 => {
                let mut second = ApplyEdit::renaming(&path);
                for changes in second.changes.as_mut().unwrap().values_mut() {
                    changes[0].new_text = "SECOND".into();
                }
                edit.app
                    .world_mut()
                    .write_message(crate::lsp::manager::LspRequestedEdit {
                        entity: view,
                        root: temp.path().into(),
                        result: Ok(second),
                        origin: Some(origin),
                    });
            }
            _ => unreachable!(),
        }
        let before = edit.text(view);
        edit.app.update();
        assert_eq!(
            edit.text(view),
            if change == 0 || change == 5 {
                "1 two 3\n".to_string()
            } else {
                before
            }
        );
        assert_eq!(std::fs::read_to_string(&path).unwrap(), ApplyEdit::BEFORE);
    }
}

#[test]
fn a_rename_reply_edits_the_panes_the_way_an_apply_edit_request_does() {
    let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
    let path = temp.path().join("main.rs");
    std::fs::write(&path, ApplyEdit::BEFORE).unwrap();

    let mut edit = ApplyEdit::renamed(&path, 2);
    edit.app.update();

    for view in edit.views.clone() {
        assert_eq!(edit.text(view), "1 two 3\n");
    }
}

#[test]
fn apply_edit_reaches_every_pane_showing_the_file() {
    let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
    let path = temp.path().join("main.rs");
    std::fs::write(&path, ApplyEdit::BEFORE).unwrap();

    let mut edit = ApplyEdit::with_edit(&path, 2);
    edit.app.update();

    for view in edit.views.clone() {
        assert_eq!(edit.text(view), "1 two 3\n");
        assert!(
            crate::host::editor::Edit::read(edit.app.world(), view)
                .unwrap()
                .core
                .revision
                .dirty,
            "an applied edit leaves the buffer dirty for the user to save"
        );
    }
    assert_eq!(
        std::fs::read_to_string(&path).unwrap(),
        ApplyEdit::BEFORE,
        "an open document is edited in the buffer, not written behind the user"
    );
}

#[test]
fn the_whole_edit_undoes_in_one_step() {
    let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
    let path = temp.path().join("main.rs");
    std::fs::write(&path, ApplyEdit::BEFORE).unwrap();

    let mut edit = ApplyEdit::with_edit(&path, 1);
    edit.app.update();
    let view = edit.views[0];
    assert_eq!(edit.text(view), "1 two 3\n");

    edit.undo(view);
    assert_eq!(edit.text(view), ApplyEdit::BEFORE);
}

#[test]
fn panes_that_have_drifted_apart_are_refused_rather_than_corrupted() {
    let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
    let path = temp.path().join("main.rs");
    std::fs::write(&path, ApplyEdit::BEFORE).unwrap();

    let mut edit = ApplyEdit::with_edit(&path, 2);
    let second = edit.views[1];
    crate::host::editor::Edit::get_mut(edit.app.world_mut(), second)
        .unwrap()
        .core
        .apply(EditCommand::InsertText("MINE ".to_string()));
    edit.app.update();

    assert_eq!(
        edit.text(edit.views[0]),
        ApplyEdit::BEFORE,
        "left untouched"
    );
    assert_eq!(edit.text(second), "MINE one two three\n", "left untouched");

    let reply = edit.sent.try_recv().expect("the server must be answered");
    assert_eq!(reply["result"]["applied"], false);
    assert!(
        reply["result"]["failureReason"]
            .as_str()
            .is_some_and(|reason| reason.contains("different contents")),
        "the server is told why: {reply}"
    );
}

#[test]
fn the_server_is_told_the_edit_applied() {
    let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
    let path = temp.path().join("main.rs");
    std::fs::write(&path, ApplyEdit::BEFORE).unwrap();

    let mut edit = ApplyEdit::with_edit(&path, 1);
    edit.app.update();

    let reply = edit.sent.try_recv().expect("the server must be answered");
    assert_eq!(reply["id"], 1000);
    assert_eq!(reply["result"]["applied"], true);
}

#[test]
fn a_document_no_pane_shows_is_edited_on_disk() {
    let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
    let path = temp.path().join("closed.rs");
    std::fs::write(&path, ApplyEdit::BEFORE).unwrap();

    let mut edit = ApplyEdit::with_edit(&path, 0);
    edit.app.update();

    assert_eq!(std::fs::read_to_string(&path).unwrap(), "1 two 3\n");
    assert_eq!(edit.sent.try_recv().unwrap()["result"]["applied"], true);
}

#[test]
#[allow(clippy::mutable_key_type)]
fn a_later_invalid_document_leaves_earlier_documents_untouched() {
    let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
    let first = temp.path().join("a.rs");
    let invalid = temp.path().join("z.rs");
    std::fs::write(&first, ApplyEdit::BEFORE).unwrap();
    std::fs::write(&invalid, ApplyEdit::BEFORE).unwrap();

    let uri =
        |path: &Path| -> lsp_types::Uri { format!("file://{}", path.display()).parse().unwrap() };
    let mut changes = std::collections::HashMap::new();
    changes.insert(
        uri(&first),
        vec![lsp_types::TextEdit {
            range: lsp_types::Range {
                start: lsp_types::Position {
                    line: 0,
                    character: 0,
                },
                end: lsp_types::Position {
                    line: 0,
                    character: 3,
                },
            },
            new_text: "1".to_string(),
        }],
    );
    changes.insert(
        uri(&invalid),
        vec![
            lsp_types::TextEdit {
                range: lsp_types::Range {
                    start: lsp_types::Position {
                        line: 0,
                        character: 0,
                    },
                    end: lsp_types::Position {
                        line: 0,
                        character: 4,
                    },
                },
                new_text: "invalid".to_string(),
            },
            lsp_types::TextEdit {
                range: lsp_types::Range {
                    start: lsp_types::Position {
                        line: 0,
                        character: 2,
                    },
                    end: lsp_types::Position {
                        line: 0,
                        character: 6,
                    },
                },
                new_text: "overlap".to_string(),
            },
        ],
    );
    let mut edit = ApplyEdit::with_workspace_edit(
        &first,
        0,
        lsp_types::WorkspaceEdit {
            changes: Some(changes),
            ..Default::default()
        },
    );

    edit.app.update();

    assert_eq!(std::fs::read_to_string(&first).unwrap(), ApplyEdit::BEFORE);
    assert_eq!(
        std::fs::read_to_string(&invalid).unwrap(),
        ApplyEdit::BEFORE
    );
    let reply = edit.sent.try_recv().unwrap();
    assert_eq!(reply["result"]["applied"], false);
}

#[test]
fn multiple_text_document_edits_for_the_same_file_fold_sequentially() {
    let temp = vmux_test::TestTempDir::new("vmux-ed-ost-workspace-edit-tests").unwrap();
    let path = temp.path().join("main.rs");
    std::fs::write(&path, ApplyEdit::BEFORE).unwrap();

    let uri: lsp_types::Uri = url::Url::from_file_path(&path)
        .unwrap()
        .as_str()
        .parse()
        .unwrap();
    let request = lsp_types::WorkspaceEdit {
        document_changes: Some(lsp_types::DocumentChanges::Edits(vec![
            lsp_types::TextDocumentEdit {
                text_document: lsp_types::OptionalVersionedTextDocumentIdentifier {
                    uri: uri.clone(),
                    version: None,
                },
                edits: vec![lsp_types::OneOf::Left(lsp_types::TextEdit {
                    range: lsp_types::Range {
                        start: lsp_types::Position::new(0, 0),
                        end: lsp_types::Position::new(0, 3),
                    },
                    new_text: "FIRST".into(),
                })],
            },
            lsp_types::TextDocumentEdit {
                text_document: lsp_types::OptionalVersionedTextDocumentIdentifier {
                    uri,
                    version: None,
                },
                edits: vec![lsp_types::OneOf::Left(lsp_types::TextEdit {
                    range: lsp_types::Range {
                        start: lsp_types::Position::new(0, 10),
                        end: lsp_types::Position::new(0, 15),
                    },
                    new_text: "THIRD".into(),
                })],
            },
        ])),
        ..Default::default()
    };

    let mut open = ApplyEdit::with_workspace_edit(&path, 1, request.clone());
    open.app.update();
    assert_eq!(open.sent.try_recv().unwrap()["result"]["applied"], true);
    assert_eq!(open.text(open.views[0]), "FIRST two THIRD\n");
    open.undo(open.views[0]);
    assert_eq!(open.text(open.views[0]), ApplyEdit::BEFORE);

    let mut closed = ApplyEdit::with_workspace_edit(&path, 0, request);
    closed.app.update();
    assert_eq!(closed.sent.try_recv().unwrap()["result"]["applied"], true);
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "FIRST two THIRD\n");
}
