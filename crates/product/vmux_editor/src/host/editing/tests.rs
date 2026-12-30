use super::*;
use crate::host::status::SharedFileViewMode;
use vmux_ecs::UiEvent;

mod edit_flow_tests {
    use std::path::PathBuf;

    use super::*;
    use crate::edit::buffer::TextBuffer;
    use crate::edit::document::{Mode, Revision};
    use crate::edit::{Document, EditMode};
    use crate::host::markdown::ParsedNote;
    use crate::keymap::vim::{RecordedDispatch, VimInput, VimKeymap};
    use crate::keymap::{KeyInput, Mods};

    #[test]
    fn find_requests_update_the_targeted_editor_state() {
        let mut app = App::new();
        app.add_observer(open_file_find)
            .add_observer(close_file_find);
        let first = app.world_mut().spawn(FileFindState::default()).id();
        let second = app.world_mut().spawn(FileFindState::default()).id();

        app.world_mut().trigger(FileFindOpenRequest {
            entity: first,
            forward: false,
        });

        assert_eq!(
            app.world().get::<FileFindState>(first).unwrap(),
            &FileFindState {
                open: true,
                forward: false,
                query: String::new(),
                regex: false,
                revision: 1,
            }
        );
        assert_eq!(
            app.world().get::<FileFindState>(second).unwrap(),
            &FileFindState::default()
        );

        app.world_mut().trigger(FileFindCloseRequest::from(first));

        assert_eq!(
            app.world().get::<FileFindState>(first).unwrap(),
            &FileFindState {
                open: false,
                forward: false,
                query: String::new(),
                regex: false,
                revision: 2,
            }
        );
    }

    #[test]
    fn vim_dd_deletes_line_via_keymap_and_core() {
        let mut app = App::new();
        app.add_plugins((document::DocumentPlugin, input::InputPlugin));
        let entity = app
            .world_mut()
            .spawn(Document::from((
                PathBuf::from("a.txt"),
                "Plain Text".into(),
                "one\ntwo\nthree\n",
                EditMode::Normal,
            )))
            .id();
        for key in ["d", "d"] {
            let mode = app.world().get::<Mode>(entity).unwrap().value;
            let mut parser = app.world_mut().get_mut::<VimKeymap>(entity).unwrap();
            let mut input = VimInput {
                parser: &mut parser,
                mode,
            };
            let mut commands = Vec::new();
            let _ = RecordedDispatch::from((
                &mut input,
                &KeyInput {
                    key: key.into(),
                    mods: Mods::default(),
                    repeat: false,
                },
                &mut commands,
            ));
            EditRequest::new(entity, commands).emit_world(app.world_mut());
        }
        assert_eq!(
            (app.world().get::<TextBuffer>(entity).unwrap())
                .rope
                .to_string(),
            "two\nthree\n"
        );
    }

    #[test]
    fn vscode_typing_inserts_and_marks_dirty() {
        let mut app = App::new();
        app.add_plugins((document::DocumentPlugin, input::InputPlugin));
        let entity = app
            .world_mut()
            .spawn(Document::from((
                PathBuf::from("a.txt"),
                "Plain Text".into(),
                "",
                EditMode::Insert,
            )))
            .id();
        EditRequest::new(entity, vec![EditCommand::InsertText("hello".into())])
            .emit_world(app.world_mut());
        assert_eq!(
            (app.world().get::<TextBuffer>(entity).unwrap())
                .rope
                .to_string(),
            "hello"
        );
        assert!(app.world().get::<Revision>(entity).unwrap().dirty);
    }

    #[test]
    fn repeated_navigation_advances_two_steps_without_accelerating_edits() {
        assert_eq!(
            EditRequest::new(Entity::PLACEHOLDER, vec![EditCommand::Move(Motion::Down)])
                .accelerated_navigation(true)
                .commands,
            [
                EditCommand::Move(Motion::Down),
                EditCommand::Move(Motion::Down)
            ]
        );
        assert_eq!(
            EditRequest::new(Entity::PLACEHOLDER, vec![EditCommand::DeleteBack])
                .accelerated_navigation(true)
                .commands,
            [EditCommand::DeleteBack]
        );
    }

    #[test]
    fn a_held_scroll_key_covers_the_same_ground_as_a_held_motion_key() {
        let held = |command| {
            EditRequest::new(Entity::PLACEHOLDER, vec![command])
                .accelerated_navigation(true)
                .commands
        };
        let rows = |cmds: Vec<EditCommand>| {
            cmds.iter()
                .map(|cmd| match cmd {
                    EditCommand::ScrollViewport(lines) => *lines,
                    EditCommand::Move(Motion::Down) => 1,
                    EditCommand::Move(Motion::Up) => -1,
                    other => panic!("unexpected {other:?}"),
                })
                .sum::<i32>()
        };

        assert_eq!(
            rows(held(EditCommand::ScrollViewport(1))),
            rows(held(EditCommand::Move(Motion::Down)))
        );
        assert_eq!(
            rows(held(EditCommand::ScrollViewport(-1))),
            rows(held(EditCommand::Move(Motion::Up)))
        );
    }

    #[test]
    fn repeated_note_navigation_skips_a_separator_after_the_first_step() {
        let blocks = ParsedNote::parse("- one\n- two\n\nnext\n").blocks;
        let commands = EditRequest::new(Entity::PLACEHOLDER, vec![EditCommand::Move(Motion::Down)])
            .accelerated_navigation(true)
            .remapped_for_note(&blocks, 0)
            .commands;
        assert_eq!(
            commands,
            [
                EditCommand::Move(Motion::Down),
                EditCommand::Move(Motion::Down),
                EditCommand::Move(Motion::Down),
            ]
        );
    }
}

mod input_lifecycle_tests {
    use std::fs;
    use std::path::PathBuf;

    use super::*;
    use crate::EditorSettings;
    use crate::edit::buffer::TextBuffer;
    use crate::edit::document::{Revision, SearchState};
    use crate::edit::{Document, EditMode};
    use crate::encoding::EncodingPlugin;
    use crate::host::editor::{Edit, FileDocumentRevision, FileView};
    use crate::host::file_lifecycle::{FileLifecyclePlugin, FileLoadTask};
    use crate::host::media::MediaPlugin;
    use crate::host::navigation::{CheckoutPreview, NavigationPlugin};
    use vmux_api::editor::WordWrap;
    use vmux_ecs::{PageMetadata, UiIpcPlugin};
    use vmux_manifest::settings::SettingsSection;
    use vmux_test::{App as TestApp, EntityLeakAssertion, TempDir};

    struct Fixture {
        app: App,
        entity: Entity,
        directory: TempDir,
    }

    impl Fixture {
        fn new() -> Self {
            let directory = TempDir::new("vmux-ed-src-host-editing-tests").unwrap();
            let path = directory.path().join("input.rs");
            fs::write(&path, "original\n").unwrap();
            let settings = EditorSettings {
                keymap: KeymapKind::Vim,
                ..Default::default()
            };
            let mut app = App::new();
            app.add_plugins((
                bevy_app::TaskPoolPlugin::default(),
                bevy_time::TimePlugin,
                UiIpcPlugin,
                vmux_job::JobsPlugin,
            ))
            .add_plugins((
                FileLifecyclePlugin,
                NavigationPlugin,
                EditorPlugin,
                EncodingPlugin,
            ));
            <EditorSettings as SettingsSection>::set_in(settings, app.world_mut());
            app.world_mut().insert_non_send(Browsers::default());
            app.world_mut()
                .query::<&mut ClipboardHandle>()
                .single_mut(app.world_mut())
                .unwrap()
                .0 = false;
            app.world_mut()
                .spawn(SharedFileViewMode(FileViewMode::Editor));
            let entity = app
                .world_mut()
                .spawn((
                    FileView { path },
                    FileViewport {
                        top_row: 0,
                        rows: 0,
                        wrap_columns: 0,
                        word_wrap: WordWrap::Off,
                        word_wrap_column: 80,
                        scroll_revision: 0,
                    },
                    PageMetadata::default(),
                ))
                .id();
            FileLoadTask::settle(&mut app, entity);
            Self {
                app,
                entity,
                directory,
            }
        }

        fn revision(&self) -> u64 {
            self.app
                .world()
                .get::<FileDocumentRevision>(self.entity)
                .unwrap()
                .0
        }

        fn key(&mut self, revision: u64, key: &str) {
            self.app.world_mut().commands().trigger(UiEvent {
                page: self.entity,
                payload: DocumentKeyInput {
                    revision,
                    stroke: KeyStroke {
                        key: key.into(),
                        ..Default::default()
                    },
                },
            });
        }

        fn text(&mut self, revision: u64, text: &str) {
            self.app.world_mut().commands().trigger(UiEvent {
                page: self.entity,
                payload: DocumentTextInput {
                    revision,
                    text: text.into(),
                },
            });
        }

        fn flush(&mut self) {
            self.app.world_mut().flush();
        }

        fn buffer(&self) -> String {
            (self.app.world().get::<TextBuffer>(self.entity).unwrap())
                .rope
                .to_string()
        }

        fn reopen(&mut self) {
            self.app.world_mut().trigger(UiEvent {
                page: self.entity,
                payload: FileEncodingReopenRequest {
                    encoding: FileEncoding::Utf8,
                },
            });
            FileLoadTask::settle(&mut self.app, self.entity);
        }
    }

    #[test]
    fn entering_insert_and_committing_ime_in_one_input_frame_is_undoable() {
        let mut fixture = Fixture::new();
        let revision = fixture.revision();
        fixture.key(revision, "i");
        fixture.text(revision, "あいう");
        fixture.flush();
        assert_eq!(fixture.buffer(), "あいうoriginal\n");
        fixture.key(revision, "Escape");
        fixture.flush();
        fixture.key(revision, "u");
        fixture.flush();
        assert_eq!(fixture.buffer(), "original\n");
    }

    #[test]
    fn changing_an_empty_line_accepts_committed_text_in_the_canonical_mode() {
        let mut fixture = Fixture::new();
        let revision = fixture.revision();
        fixture.key(revision, "G");
        fixture.flush();
        fixture.key(revision, "C");
        fixture.text(revision, "new");
        fixture.flush();
        assert_eq!(fixture.buffer(), "original\nnew");
    }

    #[test]
    fn editing_a_new_branch_after_undo_does_not_reuse_the_saved_state() {
        let mut fixture = Fixture::new();
        let revision = fixture.revision();
        fixture.key(revision, "i");
        fixture.text(revision, "saved:");
        fixture.flush();
        fixture.key(revision, "Escape");
        fixture.flush();
        EditRequest::new(fixture.entity, vec![EditCommand::Save])
            .emit_world(fixture.app.world_mut());
        assert_eq!(
            fs::read_to_string(fixture.directory.path().join("input.rs")).unwrap(),
            fixture.buffer()
        );
        fixture.key(revision, "u");
        fixture.flush();
        fixture.key(revision, "i");
        fixture.text(revision, "branch:");
        fixture.flush();
        let saved = fs::read_to_string(fixture.directory.path().join("input.rs")).unwrap();
        assert_ne!(fixture.buffer(), saved);
        assert!(
            fixture
                .app
                .world()
                .get::<Revision>(fixture.entity)
                .unwrap()
                .dirty
        );
    }

    #[test]
    fn same_path_replacement_refuses_the_previous_documents_dom_input() {
        let mut fixture = Fixture::new();
        let previous = fixture.revision();
        fixture.reopen();
        let current = fixture.revision();
        assert_ne!(current, previous);
        fixture.key(current, "i");
        fixture.flush();
        fixture.text(previous, "stale");
        fixture.key(previous, "ArrowRight");
        fixture.app.world_mut().commands().trigger(UiEvent {
            page: fixture.entity,
            payload: DocumentPointerInput {
                revision: previous,
                line: 0,
                col: 5,
                extend: false,
                add: false,
            },
        });
        fixture.app.world_mut().commands().trigger(UiEvent {
            page: fixture.entity,
            payload: DocumentFindInput {
                revision: previous,
                query: "original".into(),
                forward: true,
                ..Default::default()
            },
        });
        fixture.flush();
        assert_eq!(fixture.buffer(), "original\n");
        assert_eq!(
            Edit::read(fixture.app.world(), fixture.entity)
                .unwrap()
                .core
                .primary()
                .head,
            0
        );
        assert!(
            fixture
                .app
                .world()
                .get::<SearchState>(fixture.entity)
                .unwrap()
                .query
                .is_none()
        );
        fixture.text(current, "fresh");
        fixture.flush();
        assert_eq!(fixture.buffer(), "freshoriginal\n");
    }

    #[test]
    fn decoded_operations_cannot_mutate_a_replaced_document_incarnation() {
        let mut fixture = Fixture::new();
        let previous = fixture
            .app
            .world()
            .get::<Revision>(fixture.entity)
            .unwrap()
            .identity;
        EditRequest::new(
            fixture.entity,
            vec![EditCommand::InsertText("stale".into())],
        )
        .emit(previous, &mut fixture.app.world_mut().commands());
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.entity)
            .insert(Document::from((
                fixture.directory.path().join("input.rs"),
                "Rust".into(),
                "replacement\n",
                EditMode::Insert,
            )));
        fixture.flush();
        assert_eq!(fixture.buffer(), "replacement\n");
        EditRequest::new(
            fixture.entity,
            vec![EditCommand::InsertText("fresh".into())],
        )
        .emit_world(fixture.app.world_mut());
        assert_eq!(fixture.buffer(), "freshreplacement\n");
    }

    #[test]
    fn refused_preview_ime_does_not_enter_replay_or_undo_history() {
        let mut fixture = Fixture::new();
        let revision = fixture.revision();
        let path = fixture.directory.path().join("input.rs");
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.entity)
            .insert(CheckoutPreview(FileCheckoutState {
                path: path.to_string_lossy().into_owned(),
                repository: fixture.directory.path().to_string_lossy().into_owned(),
                checkout: fixture.directory.path().to_string_lossy().into_owned(),
                read_only: true,
            }));
        fixture.key(revision, "i");
        fixture.text(revision, "refused");
        fixture.flush();
        assert_eq!(fixture.buffer(), "original\n");
        fixture
            .app
            .world_mut()
            .entity_mut(fixture.entity)
            .remove::<CheckoutPreview>();
        fixture.key(revision, "Escape");
        fixture.flush();
        fixture.key(revision, ".");
        fixture.flush();
        fixture.key(revision, "u");
        fixture.flush();
        assert_eq!(fixture.buffer(), "original\n");
        assert!(
            !fixture
                .app
                .world()
                .get::<Revision>(fixture.entity)
                .unwrap()
                .dirty
        );
    }

    #[test]
    fn editor_document_lifecycle_has_zero_entity_leaks_over_100_cycles() {
        let mut harness =
            TestApp::new(1_700_000_000_000).with_plugins((EditExecutionPlugin, MediaPlugin));
        let mut iteration = 0usize;

        let _ = EntityLeakAssertion::from((&mut harness.app, 100, |app: &mut App| {
            iteration += 1;
            let path = PathBuf::from(format!("/tmp/doc_{iteration}.rs"));
            let entity = app
                .world_mut()
                .spawn((
                    FileView { path: path.clone() },
                    Document::from((path, "Rust".into(), "fn main() {}\n", EditMode::Insert)),
                ))
                .id();
            app.update();

            EditRequest::new(
                entity,
                vec![
                    EditCommand::InsertText("pub ".into()),
                    EditCommand::ReplaceText(format!("pub fn main_{iteration}() {{}}\n")),
                    EditCommand::Undo,
                    EditCommand::Redo,
                ],
            )
            .emit_world(app.world_mut());
            app.update();

            app.world_mut().entity_mut(entity).despawn();
            app.update();
            app.update();
        }));
    }
}
