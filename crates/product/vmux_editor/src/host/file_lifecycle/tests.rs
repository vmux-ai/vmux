use std::fs;
#[cfg(unix)]
use std::os::unix::fs::symlink;
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant};

use bevy_app::{App, TaskPoolPlugin};
use bevy_ecs::component::StorageType;
use bevy_time::TimePlugin;
use url::Url;
use vmux_api::editor::WordWrap;
use vmux_cef::prelude::Browsers;
use vmux_ecs::time::{Clock, ClockAdvanced};
use vmux_ecs::watch::{
    FileWatchEvent, FileWatchEventKind, FileWatchPlugin, SuppressWatchPath, WatchSuppression,
};
use vmux_job::JobsPlugin;
use vmux_lsp::{LspPlugin, lsp_types};
use vmux_test::{TempDir, TestCorePlugins};

use super::*;
use crate::EditorSettings;
use crate::host::edit::EditCommand;
use crate::host::editing::{ClipboardHandle, EditExecutionPlugin, EditRequest};
use crate::host::editor::{Edit, FileView};
use crate::host::viewport::FileViewport;
use crate::host::workspace_edit::WorkspaceEditPlugin;
use crate::lsp::manager::ManagerPlugin;
use crate::lsp::manager_page::PackageInstallRequest;
use crate::lsp::registry::RegistryPlugin;
use crate::lsp::server_request::{
    ApplyEditInput, ReplyHandle, ServerInputSender, ServerRequestPlugin,
};
use crate::lsp::wire::RequestId;

impl FileView {
    fn test_app() -> App {
        let mut app = App::new();
        app.add_plugins((
            (TaskPoolPlugin::default(), TimePlugin, JobsPlugin),
            FileLifecyclePlugin,
        ))
        .insert_non_send(Browsers::default());
        app
    }

    fn test_bundle(path: PathBuf) -> impl Bundle {
        (
            FileView { path },
            FileViewport {
                top_row: 0,
                rows: 0,
                wrap_columns: 0,
                word_wrap: WordWrap::default(),
                word_wrap_column: 80,
                scroll_revision: 0,
            },
        )
    }
}

#[test]
fn missing_file_view_loads_when_file_is_created() {
    let temp = TempDir::new("vmux-ed-src-host-file-lifecycle").unwrap();
    let parent = temp.path().join("created-after-open");
    let path = parent.join("file.txt");
    let mut app = FileView::test_app();
    let entity = app
        .world_mut()
        .spawn(FileView::test_bundle(path.clone()))
        .id();

    FileLoadTask::settle(&mut app, entity);
    assert!(
        app.world()
            .get::<FileBuffer>(entity)
            .unwrap()
            .language
            .starts_with("__error__:cannot open")
    );

    fs::create_dir(&parent).unwrap();
    fs::write(&path, "created\n").unwrap();
    app.world_mut().write_message(FileWatchEvent::changed(
        vec![parent],
        FileWatchEventKind::Other,
    ));
    FileLoadTask::settle(&mut app, entity);

    assert_eq!(
        Edit::read(app.world(), entity)
            .unwrap()
            .core
            .buffer
            .rope
            .to_string(),
        "created\n"
    );
}

#[test]
fn navigating_to_another_directory_reloads_its_entries() {
    let temp = TempDir::new("vmux-ed-src-host-file-lifecycle").unwrap();
    let first = temp.path().join("first");
    fs::create_dir(&first).unwrap();
    fs::write(first.join("first.txt"), "").unwrap();
    let second = temp.path().join("second");
    fs::create_dir(&second).unwrap();
    fs::write(second.join("second.txt"), "").unwrap();

    let mut app = FileView::test_app();
    let entity = app.world_mut().spawn(FileView::test_bundle(first)).id();
    FileLoadTask::settle(&mut app, entity);
    assert!(
        app.world()
            .get::<FileDir>(entity)
            .unwrap()
            .entries
            .iter()
            .any(|entry| entry.name == "first.txt")
    );

    app.world_mut().get_mut::<FileView>(entity).unwrap().path = second;
    app.world_mut().entity_mut(entity).remove::<FileDir>();
    FileLoadTask::settle(&mut app, entity);
    let dir = app.world().get::<FileDir>(entity).unwrap();
    assert!(dir.entries.iter().any(|entry| entry.name == "second.txt"));
    assert!(!dir.entries.iter().any(|entry| entry.name == "first.txt"));
}

#[test]
fn file_reload_requested_uses_sparse_set_storage() {
    let mut world = World::new();
    let id = world.register_component::<FileReloadRequested>();
    assert_eq!(
        world.components().get_info(id).unwrap().storage_type(),
        StorageType::SparseSet
    );
}

#[test]
fn lsp_edits_commit_with_the_file_watch_and_document_pipeline_installed() {
    let directory = TempDir::new("vmux-ed-writes-lsp").unwrap();
    let path = directory.write_file("file.txt", "one two three\n").unwrap();
    let mut app = App::new();
    app.add_plugins((
        (TaskPoolPlugin::default(), TimePlugin),
        TestCorePlugins,
        JobsPlugin,
        FileLifecyclePlugin,
        EditExecutionPlugin,
        WorkspaceEditPlugin,
        ServerRequestPlugin,
        LspPlugin,
        ManagerPlugin,
    ))
    .insert_non_send(Browsers::default())
    .add_message::<PackageInstallRequest>();
    app.world_mut()
        .query::<&mut ClipboardHandle>()
        .single_mut(app.world_mut())
        .unwrap()
        .0 = false;
    app.world_mut().spawn(EditorSettings::default());
    app.add_plugins(RegistryPlugin::<crate::Feature>::default());
    app.update();

    let sender = app
        .world_mut()
        .query::<&ServerInputSender>()
        .single(app.world())
        .unwrap()
        .clone();
    let (outgoing, reply) = mpsc::sync_channel(64);
    sender
        .apply_edits
        .send(ApplyEditInput {
            reply: ReplyHandle {
                id: RequestId::Number(1000),
                outgoing,
            },
            root: directory.path().to_path_buf(),
            server: None,
            transport: None,
            params: lsp_types::ApplyWorkspaceEditParams {
                label: None,
                edit: lsp_types::WorkspaceEdit {
                    document_changes: Some(lsp_types::DocumentChanges::Edits(vec![
                        lsp_types::TextDocumentEdit {
                            text_document: lsp_types::OptionalVersionedTextDocumentIdentifier {
                                uri: Url::from_file_path(&path)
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
        fs::read_to_string(&path).unwrap(),
        "replacement two three\n"
    );
    app.update();
    let canonical = path.canonicalize().unwrap();
    let now = Instant::from(app.world().resource::<Clock>());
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
    let directory = TempDir::new("vmux-ed-writes-sym").unwrap();
    let written = directory.write_file("written.txt", "saved").unwrap();
    let target = directory.write_file("target.txt", "external").unwrap();
    let identity = written.canonicalize().unwrap();
    let mut app = App::new();
    app.add_plugins(FileWatchPlugin);
    let request = SuppressWatchPath::from(&written);
    fs::remove_file(&written).unwrap();
    symlink(&target, &written).unwrap();
    app.world_mut().write_message(request);
    app.update();
    let mut suppressions = app.world_mut().query::<&WatchSuppression>();
    let paths: Vec<_> = suppressions
        .iter(app.world())
        .map(|entry| entry.path.clone())
        .collect();
    assert_eq!(paths, [identity]);
    assert_ne!(paths[0], target.canonicalize().unwrap());
    assert_eq!(fs::read_to_string(target).unwrap(), "external");
}

#[test]
fn out_of_order_writes_reuse_a_recent_receipt_until_it_expires() {
    let directory = TempDir::new("vmux-ed-writes-order").unwrap();
    let path = directory.join("file.txt");
    let clock = Clock::from((Instant::now(), 1_700_000_000_000));
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins(FileWatchPlugin);
    for text in ["first", "latest"] {
        fs::write(&path, text).unwrap();
        app.world_mut()
            .write_message(SuppressWatchPath::from(&path));
    }
    app.world_mut().write_message(SuppressWatchPath {
        ttl: Duration::from_millis(100),
        ..SuppressWatchPath::from(&path)
    });
    app.update();
    let receipts: Vec<_> = app
        .world_mut()
        .query::<(Entity, &WatchSuppression)>()
        .iter(app.world())
        .map(|(entity, entry)| (entity, entry.path.clone()))
        .collect();
    assert_eq!(receipts.len(), 1);
    assert_eq!(receipts[0].1, path.canonicalize().unwrap());
    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(1)));
    app.update();
    assert!(app.world().get_entity(receipts[0].0).is_ok());
    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(2)));
    app.update();
    assert!(app.world().get_entity(receipts[0].0).is_err());
    assert_eq!(fs::read_to_string(path).unwrap(), "latest");
}

#[test]
fn editor_save_suppresses_its_callback_and_expiry_allows_an_external_reload() {
    let directory = TempDir::new("vmux-ed-writes-save").unwrap();
    let path = directory.write_file("file.txt", "original\n").unwrap();
    let clock = Clock::from((Instant::now(), 1_700_000_000_000));
    let mut app = App::new();
    app.insert_resource(clock.clone())
        .add_plugins((
            (TaskPoolPlugin::default(), TimePlugin),
            TestCorePlugins,
            JobsPlugin,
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
        .spawn(FileView::test_bundle(path.clone()))
        .id();
    FileLoadTask::settle(&mut app, view);
    EditRequest::new(view, vec![EditCommand::Save]).emit_world(app.world_mut());
    app.world_mut().write_message(FileWatchEvent::changed(
        vec![path.clone()],
        FileWatchEventKind::Modified,
    ));
    app.update();
    assert!(app.world().get::<FileLoadTask>(view).is_none());
    assert!(Edit::read(app.world(), view).is_some());
    let suppressions: Vec<_> = app
        .world_mut()
        .query_filtered::<Entity, With<WatchSuppression>>()
        .iter(app.world())
        .collect();
    assert_eq!(suppressions.len(), 1);
    let _ = ClockAdvanced::from((&*clock, Duration::from_secs(3)));
    fs::write(&path, "external\n").unwrap();
    app.world_mut().write_message(FileWatchEvent::changed(
        vec![path],
        FileWatchEventKind::Modified,
    ));
    FileLoadTask::settle(&mut app, view);
    assert_eq!(
        Edit::read(app.world(), view)
            .unwrap()
            .core
            .buffer
            .rope
            .to_string(),
        "external\n"
    );
}
