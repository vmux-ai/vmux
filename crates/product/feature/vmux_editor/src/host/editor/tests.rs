use super::*;
use bevy_app::App;
use vmux_cef::prelude::Browsers;
use vmux_contract::event::{
    FileEncoding, FileEncodingReopenRequest, FileEncodingSaveRequest, FileOpenEvent,
};
use vmux_ecs::PageMetadata;
use vmux_ecs::UiEvent;

use crate::host::edit::EditCommand;
use crate::host::editing::{ClipboardHandle, EditExecutionPlugin};
use crate::host::file_lifecycle::{FileBuffer, FileLifecyclePlugin, FileLoadTask, LoadFailure};
use crate::host::navigation::NavigationPlugin;

#[test]
fn document_revision_changes_only_when_the_path_changes() {
    let mut view = FileView {
        path: PathBuf::from("/w/src/main.rs"),
    };
    let mut revision = FileDocumentRevision::default();

    let _ = crate::host::editor::FilePathReplaced::from((
        &mut view,
        &mut revision,
        PathBuf::from("/w/src/main.rs"),
    ));
    assert_eq!(revision.0, 1);

    let _ = crate::host::editor::FilePathReplaced::from((
        &mut view,
        &mut revision,
        PathBuf::from("/w/src/lib.rs"),
    ));
    assert_eq!(revision.0, 2);
}

#[test]
fn document_kind_is_owned_by_the_file_view() {
    let markdown = FileView {
        path: PathBuf::from("/w/notes/readme.MDX"),
    };
    let source = FileView {
        path: PathBuf::from("/w/src/main.rs"),
    };

    assert_eq!(
        crate::host::editor::FileViewPath(&markdown.path).document_kind(),
        vmux_contract::event::FileDocumentKind::Markdown
    );
    assert_eq!(
        crate::host::editor::FileViewPath(&source.path).document_kind(),
        vmux_contract::event::FileDocumentKind::Text
    );
}

struct Session {
    app: App,
    entity: Entity,
    dir: vmux_test::TestTempDir,
    rendered: std::sync::Arc<std::sync::Mutex<Vec<vmux_contract::event::FileUiState>>>,
}

impl Session {
    fn open(first: &str) -> Self {
        let dir = vmux_test::TestTempDir::new("vmux-ed-session").unwrap();
        let mut app = App::new();
        app.add_plugins((
            bevy_app::TaskPoolPlugin::default(),
            bevy_time::TimePlugin,
            vmux_test::TestCorePlugins,
            vmux_job::JobsPlugin,
        ))
        .add_plugins(NavigationPlugin)
        .add_plugins(FileLifecyclePlugin)
        .add_plugins((EditExecutionPlugin, crate::encoding::EncodingPlugin));
        app.world_mut().insert_non_send(Browsers::default());
        app.world_mut()
            .query::<&mut ClipboardHandle>()
            .single_mut(app.world_mut())
            .unwrap()
            .0 = false;

        let entity = app
            .world_mut()
            .spawn((
                FileView {
                    path: dir.path().join(first),
                },
                FileViewport {
                    top_row: 0,
                    rows: 0,
                    wrap_columns: 0,
                    word_wrap: vmux_api::editor::WordWrap::default(),
                    word_wrap_column: 80,
                    scroll_revision: 0,
                },
                PageMetadata::default(),
            ))
            .id();
        Self {
            app,
            entity,
            dir,
            rendered: std::sync::Arc::new(std::sync::Mutex::new(Vec::new())),
        }
    }

    fn write(&self, name: &str, text: &str) {
        std::fs::write(self.dir.path().join(name), text).unwrap();
    }

    fn write_bytes(&self, name: &str, bytes: &[u8]) {
        std::fs::write(self.dir.path().join(name), bytes).unwrap();
    }

    fn bytes(&self, name: &str) -> Vec<u8> {
        std::fs::read(self.dir.path().join(name)).unwrap()
    }

    fn encoding(&self) -> FileEncoding {
        crate::host::editor::Edit::read(self.app.world(), self.entity)
            .expect("a loaded buffer")
            .core
            .buffer
            .encoding
    }

    fn failure(&self) -> Option<LoadFailure> {
        let buffer = self.app.world().get::<FileBuffer>(self.entity)?;
        let (reason, _) = LoadFailure::parse(&buffer.language)?;
        Some(reason)
    }

    fn reopen_with_encoding(&mut self, encoding: FileEncoding) {
        self.app.world_mut().trigger(UiEvent {
            page: self.entity,
            payload: FileEncodingReopenRequest { encoding },
        });
        self.settle();
    }

    fn save_with_encoding(&mut self, encoding: FileEncoding) {
        self.app.world_mut().trigger(UiEvent {
            page: self.entity,
            payload: FileEncodingSaveRequest { encoding },
        });
        self.settle();
    }

    fn navigate_to(&mut self, name: &str) {
        self.select(name);
        self.settle();
    }

    fn select(&mut self, name: &str) {
        let path = self.dir.path().join(name).to_string_lossy().into_owned();
        self.app.world_mut().trigger(UiEvent {
            page: self.entity,
            payload: FileOpenEvent { path },
        });
        self.app.world_mut().flush();
    }

    fn present(&mut self) {
        let rendered = self.rendered.clone();
        self.app
            .add_plugins(crate::host::status::StatusPlugin)
            .add_observer(move |request: On<vmux_contract::FileUiStateWrite>| {
                let state = <vmux_contract::event::FileUiState as vmux_api::UiState>::from_updates(
                    None,
                    vec![request.update.clone()],
                );
                if state.document.meta.is_some() {
                    rendered.lock().unwrap().push(state);
                }
            });
        <crate::EditorSettings as vmux_feature::settings::SettingsSection>::ensure_in(
            self.app.world_mut(),
        );
        self.app
            .world_mut()
            .entity_mut(self.entity)
            .insert(vmux_ecs::page::PageReady);
        self.app
            .world_mut()
            .get_mut::<FileViewport>(self.entity)
            .unwrap()
            .rows = 20;
        self.app
            .world_mut()
            .non_send_mut::<Browsers>()
            .set_externally_hosted(self.entity);
    }

    fn settle(&mut self) {
        FileLoadTask::settle(&mut self.app, self.entity);
    }

    fn type_into_buffer(&mut self, text: &str) {
        crate::host::editing::EditRequest::new(
            self.entity,
            vec![EditCommand::InsertText(text.to_string())],
        )
        .emit_world(self.app.world_mut());
        self.app.world_mut().flush();
    }

    fn text(&self) -> String {
        (crate::host::editor::Edit::read(self.app.world(), self.entity)
            .unwrap()
            .core
            .buffer)
            .rope
            .to_string()
    }

    fn undo(&mut self) {
        crate::host::editing::EditRequest::new(self.entity, vec![EditCommand::Undo])
            .emit_world(self.app.world_mut());
        self.app.world_mut().flush();
    }

    const SHIFT_JIS_SAMPLE: [u8; 17] = [
        0x93, 0xFA, 0x96, 0x7B, 0x8C, 0xEA, 0x82, 0xCC, 0x83, 0x65, 0x83, 0x4C, 0x83, 0x58, 0x83,
        0x67, 0x0A,
    ];
}

#[test]
fn a_shift_jis_file_opens_and_saves_back_as_shift_jis() {
    let mut session = Session::open("main.txt");
    session.write_bytes("main.txt", &Session::SHIFT_JIS_SAMPLE);
    session.settle();

    assert_eq!(session.text(), "日本語のテキスト\n", "decoded on load");
    assert_eq!(session.encoding(), FileEncoding::ShiftJis);

    session.type_into_buffer("EDIT");
    session.save_with_encoding(FileEncoding::ShiftJis);

    let mut expected = b"EDIT".to_vec();
    expected.extend_from_slice(&Session::SHIFT_JIS_SAMPLE);
    assert_eq!(
        session.bytes("main.txt"),
        expected,
        "the file is still shift_jis, not transcoded to utf-8"
    );
}

#[test]
fn saving_a_character_the_encoding_cannot_hold_leaves_the_file_untouched() {
    let mut session = Session::open("main.txt");
    session.write_bytes("main.txt", &Session::SHIFT_JIS_SAMPLE);
    session.settle();

    session.type_into_buffer("€");
    session.save_with_encoding(FileEncoding::ShiftJis);

    assert_eq!(
        session.bytes("main.txt"),
        Session::SHIFT_JIS_SAMPLE,
        "a lossy save is refused rather than written with substitutions"
    );
}

#[test]
fn failed_save_with_encoding_preserves_buffer_encoding_and_allows_subsequent_save() {
    let mut session = Session::open("main.txt");
    session.write("main.txt", "price: 10€\n");
    session.settle();
    assert_eq!(session.encoding(), FileEncoding::Utf8);

    session.save_with_encoding(FileEncoding::ShiftJis);
    assert_eq!(session.encoding(), FileEncoding::Utf8);
    assert_eq!(session.bytes("main.txt"), "price: 10€\n".as_bytes());

    session.type_into_buffer("!");
    crate::host::editing::EditRequest::new(session.entity, vec![EditCommand::Save])
        .emit_world(session.app.world_mut());
    session.app.world_mut().flush();
    assert_eq!(session.encoding(), FileEncoding::Utf8);
    assert_eq!(session.bytes("main.txt"), "!price: 10€\n".as_bytes());
}

#[test]
fn preview_mode_rejects_save_with_encoding_without_mutating_encoding() {
    let mut session = Session::open("main.txt");
    session.write("main.txt", "hello\n");
    std::fs::create_dir(session.dir.path().join(".git")).unwrap();
    let checkout = session.dir.path().join(".worktrees/task");
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::write(checkout.join(".git"), "gitdir: ../../.git/worktrees/task\n").unwrap();
    let tab = session
        .app
        .world_mut()
        .spawn((
            vmux_contract::layout::tab::Tab {
                name: "Task".to_string(),
                startup_dir: Some(checkout.to_string_lossy().into_owned()),
            },
            vmux_contract::layout::tab::TabWorkspace {
                project_dir: session.dir.path().to_string_lossy().into_owned(),
            },
        ))
        .id();
    session
        .app
        .world_mut()
        .entity_mut(session.entity)
        .insert(ChildOf(tab));
    session.settle();
    assert_eq!(session.encoding(), FileEncoding::Utf8);

    session.save_with_encoding(FileEncoding::Utf16Le);
    assert_eq!(session.encoding(), FileEncoding::Utf8);
    assert_eq!(session.bytes("main.txt"), b"hello\n");
}

#[test]
fn reopening_with_an_encoding_redecodes_the_same_bytes() {
    let mut session = Session::open("main.txt");
    session.write_bytes("main.txt", &Session::SHIFT_JIS_SAMPLE);
    session.settle();
    assert_eq!(session.encoding(), FileEncoding::ShiftJis);

    session.reopen_with_encoding(FileEncoding::EucJp);

    assert_eq!(session.encoding(), FileEncoding::EucJp);
    assert_ne!(
        session.text(),
        "日本語のテキスト\n",
        "the override is honoured over what detection chose"
    );
}

#[test]
fn a_file_that_would_not_decode_can_be_reopened_from_the_failure_itself() {
    let mut session = Session::open("main.log");
    session.write_bytes("main.log", b"caf\xe9\x00\x00 log\x00");
    session.settle();

    assert_eq!(session.failure(), Some(LoadFailure::Undecodable));
    assert!(
        crate::host::editor::Edit::read(session.app.world(), session.entity).is_none(),
        "no buffer is loaded, so the footer chooser has nothing to hang off"
    );

    session.reopen_with_encoding(FileEncoding::Iso8859_1);

    assert_eq!(
        session.failure(),
        None,
        "the failure is cleared, not repeated"
    );
    assert_eq!(session.encoding(), FileEncoding::Iso8859_1);
    assert_eq!(session.text(), "café\u{0}\u{0} log\u{0}");
}

#[test]
fn a_failure_no_encoding_can_rescue_is_not_offered_one() {
    let mut session = Session::open("gone.log");
    session.settle();

    assert_eq!(session.failure(), Some(LoadFailure::Fatal));
}

#[test]
fn an_encoding_chosen_for_one_file_does_not_follow_the_pane_to_the_next() {
    let mut session = Session::open("main.txt");
    session.write_bytes("main.txt", &Session::SHIFT_JIS_SAMPLE);
    session.write("plain.txt", "ascii\n");
    session.settle();

    session.reopen_with_encoding(FileEncoding::Utf16Le);
    assert_eq!(session.encoding(), FileEncoding::Utf16Le);

    session.navigate_to("plain.txt");

    assert_eq!(session.encoding(), FileEncoding::Utf8);
    assert_eq!(session.text(), "ascii\n");
}

#[test]
fn returning_to_a_file_keeps_its_undo_history() {
    let mut session = Session::open("main.rs");
    session.write("main.rs", "one\n");
    session.write("lib.rs", "two\n");
    session.settle();
    assert_eq!(session.text(), "one\n");

    session.type_into_buffer("EDIT");
    assert_eq!(session.text(), "EDITone\n");

    session.navigate_to("lib.rs");
    assert_eq!(session.text(), "two\n");

    session.navigate_to("main.rs");
    assert_eq!(
        session.text(),
        "EDITone\n",
        "unsaved edit survives the round trip"
    );
    session.undo();
    assert_eq!(
        session.text(),
        "one\n",
        "and so does the undo tree behind it"
    );
}

#[test]
fn another_checkout_refuses_typing_and_save_until_it_is_the_spaces_checkout() {
    let mut session = Session::open("main.rs");
    session.write("main.rs", "original\n");
    std::fs::create_dir(session.dir.path().join(".git")).unwrap();
    let checkout = session.dir.path().join(".worktrees/task");
    std::fs::create_dir_all(&checkout).unwrap();
    std::fs::write(checkout.join(".git"), "gitdir: ../../.git/worktrees/task\n").unwrap();
    let tab = session
        .app
        .world_mut()
        .spawn((
            vmux_contract::layout::tab::Tab {
                name: "Task".to_string(),
                startup_dir: Some(checkout.to_string_lossy().into_owned()),
            },
            vmux_contract::layout::tab::TabWorkspace {
                project_dir: session.dir.path().to_string_lossy().into_owned(),
            },
        ))
        .id();
    session
        .app
        .world_mut()
        .entity_mut(session.entity)
        .insert(ChildOf(tab));
    session.settle();
    session.type_into_buffer("BLOCKED");
    crate::host::editing::EditRequest::new(session.entity, vec![EditCommand::Save])
        .emit_world(session.app.world_mut());
    session.app.world_mut().flush();
    assert_eq!(session.text(), "original\n");
    assert_eq!(session.bytes("main.rs"), b"original\n");
    session
        .app
        .world_mut()
        .get_mut::<vmux_contract::layout::tab::Tab>(tab)
        .unwrap()
        .startup_dir = Some(session.dir.path().to_string_lossy().into_owned());
    session.app.update();
    session.type_into_buffer("ALLOWED");
    crate::host::editing::EditRequest::new(session.entity, vec![EditCommand::Save])
        .emit_world(session.app.world_mut());
    session.app.world_mut().flush();
    assert_eq!(session.bytes("main.rs"), b"ALLOWEDoriginal\n");
    session.write(".worktrees/task/other.rs", "feature\n");
    session.navigate_to(".worktrees/task/other.rs");
    session.type_into_buffer("BLOCKED");
    assert_eq!(session.text(), "feature\n");
}

#[test]
fn archiving_the_editor_moves_unsaved_buffers_and_undo_without_saving() {
    let mut session = Session::open("main.rs");
    session.app.add_plugins(crate::host::explorer::TabsPlugin);
    session
        .app
        .world_mut()
        .entity_mut(session.entity)
        .insert(crate::host::explorer::ExplorerState::default());
    session
        .app
        .world_mut()
        .get_mut::<PageMetadata>(session.entity)
        .unwrap()
        .url = crate::host::editor::FileViewPath(&session.dir.path().join("main.rs")).url();
    session.write("main.rs", "original\n");
    session.write("lib.rs", "other\n");
    session.settle();
    session.type_into_buffer("EDIT");
    session.navigate_to("lib.rs");
    session.navigate_to("main.rs");
    let missing = session.app.world_mut().spawn_empty().id();
    session.app.world_mut().despawn(missing);
    session
        .app
        .world_mut()
        .trigger(vmux_ecs::page::ArchiveCaptureRequest {
            archive: missing,
            source: session.entity,
        });
    session.app.world_mut().flush();
    assert_eq!(session.text(), "EDIToriginal\n");
    let archive = session.app.world_mut().spawn_empty().id();
    session
        .app
        .world_mut()
        .trigger(vmux_ecs::page::ArchiveCaptureRequest {
            archive,
            source: session.entity,
        });
    session.app.world_mut().flush();
    session.app.world_mut().entity_mut(session.entity).despawn();
    session
        .app
        .world_mut()
        .trigger(vmux_ecs::page::ArchiveRestoreRequest {
            stack: missing,
            archive,
        });
    session.app.world_mut().flush();
    let stack = session.app.world_mut().spawn_empty().id();
    session
        .app
        .world_mut()
        .trigger(vmux_ecs::page::ArchiveRestoreRequest { stack, archive });
    session.app.world_mut().flush();
    let view = session
        .app
        .world_mut()
        .spawn((
            FileView {
                path: session.dir.path().join("main.rs"),
            },
            FileViewport {
                top_row: 0,
                rows: 20,
                wrap_columns: 0,
                word_wrap: vmux_api::editor::WordWrap::default(),
                word_wrap_column: 80,
                scroll_revision: 0,
            },
            PageMetadata::default(),
            crate::host::explorer::ExplorerState::default(),
        ))
        .id();
    session
        .app
        .world_mut()
        .trigger(crate::host::explorer::RestoreEditors {
            stack,
            view: missing,
        });
    session.app.world_mut().flush();
    session
        .app
        .world_mut()
        .commands()
        .queue(crate::host::explorer::RestoreEditors { stack, view });
    session.app.world_mut().flush();
    session.entity = view;
    assert_eq!(session.text(), "EDIToriginal\n");
    assert_eq!(session.bytes("main.rs"), b"original\n");
    session.undo();
    assert_eq!(session.text(), "original\n");
}

#[test]
fn returning_to_a_loaded_tab_restores_and_projects_the_document_before_an_update() {
    let mut session = Session::open("main.rs");
    session.write("main.rs", "original\n");
    session.write("lib.rs", "other\n");
    session.present();
    session.settle();
    session.type_into_buffer("EDIT");
    session.navigate_to("lib.rs");
    session.rendered.lock().unwrap().clear();

    session.select("main.rs");

    assert_eq!(session.text(), "EDIToriginal\n");
    assert!(
        session
            .app
            .world()
            .get::<FileLoadTask>(session.entity)
            .is_none()
    );
    assert!(
        session
            .app
            .world()
            .get::<crate::host::keymap::EditorKeymap>(session.entity)
            .is_some()
    );
    assert!(
        session
            .app
            .world()
            .get::<crate::host::status::FileInitialMetaSent>(session.entity)
            .is_some()
    );
    let documents = session.rendered.lock().unwrap().clone();
    assert_eq!(documents.len(), 1);
    let document = &documents[0];
    let meta = document.document.meta.as_ref().unwrap();
    assert_eq!(
        meta.abs_path,
        session.dir.path().join("main.rs").to_string_lossy()
    );
    assert_eq!(
        meta.revision,
        session
            .app
            .world()
            .get::<FileDocumentRevision>(session.entity)
            .unwrap()
            .0
    );
    let viewport = document.viewport.content.as_ref().unwrap();
    let mut displayed = String::new();
    for span in &viewport.lines[0].spans {
        displayed.push_str(&span.text);
    }
    assert_eq!(displayed.trim_end(), "EDIToriginal");
    session.undo();
    assert_eq!(session.text(), "original\n");
}

#[test]
fn a_file_changed_while_parked_is_reloaded() {
    let mut session = Session::open("main.rs");
    session.write("main.rs", "before\n");
    session.write("lib.rs", "other\n");
    session.settle();
    assert_eq!(session.text(), "before\n");

    session.navigate_to("lib.rs");
    std::thread::sleep(std::time::Duration::from_millis(10));
    session.write("main.rs", "changed on disk\n");
    session.navigate_to("main.rs");

    assert_eq!(session.text(), "changed on disk\n");
}

#[test]
fn unsaved_edits_survive_a_file_changing_while_parked() {
    let mut session = Session::open("main.rs");
    session.write("main.rs", "before\n");
    session.write("lib.rs", "other\n");
    session.settle();

    session.type_into_buffer("MINE");
    session.navigate_to("lib.rs");
    std::thread::sleep(std::time::Duration::from_millis(10));
    session.write("main.rs", "theirs\n");
    session.navigate_to("main.rs");

    assert_eq!(session.text(), "MINEbefore\n");
}

#[test]
fn unsaved_files_are_retained_when_clean_buffer_capacity_is_exceeded() {
    let mut session = Session::open("0.rs");
    for index in 0..12 {
        session.write(&format!("{index}.rs"), "original\n");
    }
    session.settle();
    for index in 0..11 {
        session.type_into_buffer(&format!("edit{index}:"));
        session.navigate_to(&format!("{}.rs", index + 1));
    }
    session.write("0.rs", "external\n");
    session.navigate_to("0.rs");
    assert_eq!(session.text(), "edit0:original\n");
    session.navigate_to("10.rs");
    assert_eq!(session.text(), "edit10:original\n");
}

#[test]
fn parked_edits_do_not_cross_between_pages_of_the_same_file() {
    let mut session = Session::open("main.rs");
    session.write("main.rs", "original\n");
    session.write("other.rs", "other\n");
    session.settle();
    session.type_into_buffer("first:");
    session.navigate_to("other.rs");
    let first = session.entity;
    let viewport = *session.app.world().get::<FileViewport>(first).unwrap();
    session.entity = session
        .app
        .world_mut()
        .spawn((
            FileView {
                path: session.dir.path().join("main.rs"),
            },
            viewport,
            PageMetadata::default(),
        ))
        .id();
    session.settle();
    assert_eq!(session.text(), "original\n");
    session.type_into_buffer("second:");
    session.navigate_to("other.rs");
    session.navigate_to("main.rs");
    assert_eq!(session.text(), "second:original\n");
    session.entity = first;
    session.navigate_to("main.rs");
    assert_eq!(session.text(), "first:original\n");
}

#[test]
fn least_recent_clean_buffer_reloads_after_capacity_eviction() {
    let mut session = Session::open("0.rs");
    for index in 0..11 {
        session.write(&format!("{index}.rs"), "first\nsecond\n");
    }
    session.settle();
    crate::host::editing::EditRequest::new(
        session.entity,
        vec![EditCommand::Move(crate::host::edit::Motion::GotoLine(1))],
    )
    .emit_world(session.app.world_mut());
    session.app.world_mut().flush();
    let line = crate::host::editor::Edit::read(session.app.world(), session.entity)
        .unwrap()
        .cursor_line();
    assert_eq!(line, 1);
    session.navigate_to("1.rs");
    session.navigate_to("0.rs");
    assert_eq!(
        crate::host::editor::Edit::read(session.app.world(), session.entity)
            .unwrap()
            .cursor_line(),
        line
    );
    for index in 1..11 {
        session.navigate_to(&format!("{index}.rs"));
    }
    session.navigate_to("0.rs");
    assert_eq!(
        crate::host::editor::Edit::read(session.app.world(), session.entity)
            .unwrap()
            .cursor_line(),
        0
    );
    assert_eq!(session.text(), "first\nsecond\n");
}

#[test]
fn archive_transfers_unsaved_buffers_and_retirement_releases_them() {
    let mut session = Session::open("main.rs");
    session.app.add_plugins(crate::host::explorer::TabsPlugin);
    session
        .app
        .world_mut()
        .entity_mut(session.entity)
        .insert(crate::host::explorer::ExplorerState::default());
    session.write("main.rs", "main\n");
    session.write("other.rs", "other\n");
    session.settle();
    session.type_into_buffer("first:");
    session.navigate_to("other.rs");
    session.type_into_buffer("second:");
    let viewport = *session
        .app
        .world()
        .get::<FileViewport>(session.entity)
        .unwrap();
    let archive = session.app.world_mut().spawn_empty().id();
    session
        .app
        .world_mut()
        .trigger(vmux_ecs::page::ArchiveCaptureRequest {
            archive,
            source: session.entity,
        });
    session.app.world_mut().flush();
    session.app.world_mut().despawn(session.entity);
    let stack = session.app.world_mut().spawn_empty().id();
    session
        .app
        .world_mut()
        .trigger(vmux_ecs::page::ArchiveRestoreRequest { archive, stack });
    session.app.world_mut().flush();
    session.app.world_mut().despawn(archive);
    session.entity = session
        .app
        .world_mut()
        .spawn((
            FileView {
                path: session.dir.path().join("other.rs"),
            },
            viewport,
            PageMetadata::default(),
            crate::host::explorer::ExplorerState::default(),
        ))
        .id();
    session
        .app
        .world_mut()
        .commands()
        .trigger(crate::host::explorer::RestoreEditors {
            stack,
            view: session.entity,
        });
    session.app.world_mut().flush();
    session.app.world_mut().despawn(stack);
    session.settle();
    assert_eq!(session.text(), "second:other\n");
    session.navigate_to("main.rs");
    assert_eq!(session.text(), "first:main\n");
    session.app.world_mut().despawn(session.entity);
    let mut parked = session
        .app
        .world_mut()
        .query::<&crate::host::parked_edits::Parked>();
    assert_eq!(parked.iter(session.app.world()).count(), 0);
}
