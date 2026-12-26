use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
#[cfg(test)]
use vmux_lsp::lsp_types;

use super::file_lifecycle::FileChangesSet;

#[cfg(test)]
#[derive(Default)]
pub(crate) struct SelfWrites(());

pub(super) struct FileWritesPlugin;

impl Plugin for FileWritesPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(Update, FileWriteSet.before(FileChangesSet));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct FileWriteSet;

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::super::edit::EditCommand;
    use super::super::editing::{ClipboardHandle, EditExecutionPlugin, EditRequest};
    use super::super::editor::FileView;
    use super::super::file_lifecycle::{FileLifecyclePlugin, FileLoadTask};
    use super::super::viewport::FileViewport;
    use super::super::workspace_edit::WorkspaceEditPlugin;
    use super::*;
    use bevy_cef::prelude::Browsers;
    use vmux_ecs::time::Clock;
    use vmux_ecs::watch::{
        FileWatchEvent, FileWatchEventKind, FileWatchPlugin, SuppressWatchPath, WatchSuppression,
    };
    use vmux_test::{TestCorePlugins, TestTempDir};

    #[test]
    fn lsp_edits_commit_with_the_file_watch_and_document_pipeline_installed() {
        let directory = TestTempDir::new("vmux-ed-writes-lsp").unwrap();
        let path = directory.write_file("file.txt", "one two three\n").unwrap();
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TestCorePlugins,
            vmux_job::JobsPlugin,
            FileLifecyclePlugin,
            EditExecutionPlugin,
            WorkspaceEditPlugin,
            crate::lsp::server_request::ServerRequestPlugin,
            vmux_lsp::LspPlugin,
            crate::lsp::manager::ManagerPlugin,
        ))
        .insert_non_send(Browsers::default())
        .add_message::<crate::lsp::manager_page::PackageInstallRequest>();
        app.world_mut()
            .query::<&mut ClipboardHandle>()
            .single_mut(app.world_mut())
            .unwrap()
            .0 = false;
        app.world_mut().spawn(crate::EditorSettings::default());
        app.add_plugins(crate::lsp::registry::RegistryPlugin::<crate::Feature>::default());
        app.update();

        let sender = app
            .world_mut()
            .query::<&crate::lsp::server_request::ServerInputSender>()
            .single(app.world())
            .unwrap()
            .clone();
        let (outgoing, reply) = crossbeam_channel::unbounded();
        sender
            .apply_edits
            .send(crate::lsp::server_request::ApplyEditInput {
                reply: crate::lsp::server_request::ReplyHandle::new(
                    crate::lsp::wire::RequestId::Number(1000),
                    outgoing,
                ),
                root: directory.path().to_path_buf(),
                server: None,
                transport: None,
                params: lsp_types::ApplyWorkspaceEditParams {
                    label: None,
                    edit: lsp_types::WorkspaceEdit {
                        document_changes: Some(lsp_types::DocumentChanges::Edits(vec![
                            lsp_types::TextDocumentEdit {
                                text_document: lsp_types::OptionalVersionedTextDocumentIdentifier {
                                    uri: url::Url::from_file_path(&path)
                                        .unwrap()
                                        .as_str()
                                        .parse()
                                        .unwrap(),
                                    version: None,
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
                    },
                },
            })
            .unwrap();
        app.update();
        assert_eq!(reply.try_recv().unwrap()["result"]["applied"], true);
        assert_eq!(
            std::fs::read_to_string(&path).unwrap(),
            "replacement two three\n"
        );
        app.update();
        let canonical = path.canonicalize().unwrap();
        let now = app.world().resource::<Clock>().now();
        let mut suppressions = app.world_mut().query::<&WatchSuppression>();
        assert!(suppressions.iter(app.world()).any(|entry| {
            entry.path == canonical
                && entry.expires_at > now
                && (entry.author.is_none() || entry.author == Some(Entity::PLACEHOLDER))
        }));
    }

    #[cfg(unix)]
    #[test]
    fn completed_write_keeps_its_identity_when_the_path_becomes_a_symlink() {
        let directory = TestTempDir::new("vmux-ed-writes-sym").unwrap();
        let written = directory.write_file("written.txt", "saved").unwrap();
        let target = directory.write_file("target.txt", "external").unwrap();
        let identity = written.canonicalize().unwrap();
        let mut app = App::new();
        app.add_plugins((FileWatchPlugin, FileWritesPlugin));
        let request = SuppressWatchPath::new(&written);
        std::fs::remove_file(&written).unwrap();
        std::os::unix::fs::symlink(&target, &written).unwrap();
        app.world_mut().write_message(request);
        app.update();
        let mut suppressions = app.world_mut().query::<&WatchSuppression>();
        let paths: Vec<_> = suppressions
            .iter(app.world())
            .map(|entry| entry.path.clone())
            .collect();
        assert_eq!(paths, [identity]);
        assert_ne!(paths[0], target.canonicalize().unwrap());
        assert_eq!(std::fs::read_to_string(target).unwrap(), "external");
    }

    #[test]
    fn out_of_order_writes_reuse_a_recent_receipt_until_it_expires() {
        let directory = TestTempDir::new("vmux-ed-writes-order").unwrap();
        let path = directory.join("file.txt");
        let clock = Clock::fake_at(Instant::now(), 1_700_000_000_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .add_plugins((FileWatchPlugin, FileWritesPlugin));
        for text in ["first", "latest"] {
            std::fs::write(&path, text).unwrap();
            app.world_mut().write_message(SuppressWatchPath::new(&path));
        }
        app.world_mut()
            .write_message(SuppressWatchPath::new(&path).with_ttl(Duration::from_millis(100)));
        app.update();
        let receipts: Vec<_> = app
            .world_mut()
            .query::<(Entity, &WatchSuppression)>()
            .iter(app.world())
            .map(|(entity, entry)| (entity, entry.path.clone()))
            .collect();
        assert_eq!(receipts.len(), 1);
        assert_eq!(receipts[0].1, path.canonicalize().unwrap());
        clock.advance(Duration::from_secs(1));
        app.update();
        assert!(app.world().get_entity(receipts[0].0).is_ok());
        clock.advance(Duration::from_secs(2));
        app.update();
        assert!(app.world().get_entity(receipts[0].0).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "latest");
    }

    #[test]
    fn editor_save_suppresses_its_callback_and_expiry_allows_an_external_reload() {
        let directory = TestTempDir::new("vmux-ed-writes-save").unwrap();
        let path = directory.write_file("file.txt", "original\n").unwrap();
        let clock = Clock::fake_at(Instant::now(), 1_700_000_000_000);
        let mut app = App::new();
        app.insert_resource(clock.clone())
            .add_plugins((
                (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
                TestCorePlugins,
                vmux_job::JobsPlugin,
                FileLifecyclePlugin,
                EditExecutionPlugin,
            ))
            .insert_non_send(Browsers::default());
        app.world_mut()
            .query::<&mut ClipboardHandle>()
            .single_mut(app.world_mut())
            .unwrap()
            .0 = false;
        let view = app
            .world_mut()
            .spawn((
                FileView { path: path.clone() },
                FileViewport {
                    top_row: 0,
                    rows: 0,
                    wrap_columns: 0,
                    word_wrap: vmux_api::editor::WordWrap::default(),
                    word_wrap_column: 80,
                    scroll_revision: 0,
                },
            ))
            .id();
        FileLoadTask::settle(&mut app, view);
        EditRequest::new(view, vec![EditCommand::Save]).emit_world(app.world_mut());
        app.world_mut().write_message(FileWatchEvent::changed(
            vec![path.clone()],
            FileWatchEventKind::Modified,
        ));
        app.update();
        assert!(app.world().get::<FileLoadTask>(view).is_none());
        assert!(crate::host::editor::Edit::read(app.world(), view).is_some());
        let suppressions: Vec<_> = app
            .world_mut()
            .query_filtered::<Entity, With<WatchSuppression>>()
            .iter(app.world())
            .collect();
        assert_eq!(suppressions.len(), 1);
        clock.advance(Duration::from_secs(3));
        std::fs::write(&path, "external\n").unwrap();
        app.world_mut().write_message(FileWatchEvent::changed(
            vec![path],
            FileWatchEventKind::Modified,
        ));
        FileLoadTask::settle(&mut app, view);
        assert_eq!(
            (crate::host::editor::Edit::read(app.world(), view)
                .unwrap()
                .core
                .buffer)
                .rope
                .to_string(),
            "external\n"
        );
    }
}
