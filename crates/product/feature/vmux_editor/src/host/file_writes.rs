use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::file_lifecycle::FileChangesSet;
use super::fold_preferences::FileId;

#[derive(Default)]
pub(crate) struct SelfWrites(pub Inputs);

#[derive(Default)]
pub(crate) struct Inputs(Vec<Completed>);

pub(crate) struct Completed {
    pub path: PathBuf,
    pub at: Instant,
    pub author: Option<Entity>,
}

impl Inputs {
    pub(crate) fn insert(&mut self, path: PathBuf, at: Instant) {
        self.insert_by(path, at, None);
    }

    pub(crate) fn insert_by(&mut self, path: PathBuf, at: Instant, author: Option<Entity>) {
        self.0.push(Completed { path, at, author });
    }

    pub(crate) fn take(&mut self) -> Vec<Completed> {
        std::mem::take(&mut self.0)
    }
}

pub(super) struct FileWritesPlugin;

impl Plugin for FileWritesPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (receive, ApplyDeferred, expire)
                .chain()
                .after(FileWriteSet)
                .before(FileChangesSet),
        )
        .insert_non_send(SelfWrites::default());
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct FileWriteSet;

#[derive(Component)]
pub(super) struct WrittenAt {
    pub(super) at: Instant,
    pub(super) author: Option<Entity>,
}

pub(super) type WriteReceiptQuery<'w, 's> = Query<'w, 's, (&'static FileId, &'static WrittenAt)>;

pub(super) struct WriteReceipts<'a, 'w, 's>(pub(super) &'a WriteReceiptQuery<'w, 's>);

impl WriteReceipts<'_, '_, '_> {
    pub(super) fn recent_for(&self, viewer: Entity, path: &Path) -> bool {
        self.0.iter().any(|(file, receipt)| {
            file.0 == path
                && receipt.at.elapsed() < Duration::from_secs(2)
                && (receipt.author.is_none() || receipt.author == Some(viewer))
        })
    }
}

fn receive(
    input: Option<NonSendMut<SelfWrites>>,
    mut receipts: Query<(&FileId, &mut WrittenAt)>,
    mut commands: Commands,
) {
    let mut inputs = match input {
        Some(mut input) => input.0.take(),
        None => return,
    };
    inputs.sort_by(|left, right| {
        left.path
            .cmp(&right.path)
            .then(left.author.cmp(&right.author))
    });
    let mut inputs = inputs.into_iter().peekable();
    while let Some(mut input) = inputs.next() {
        while inputs
            .peek()
            .is_some_and(|next| next.path == input.path && next.author == input.author)
        {
            input.at = input.at.max(inputs.next().unwrap().at);
        }
        let mut existing = false;
        for (file, mut receipt) in &mut receipts {
            if file.0 == input.path && receipt.author == input.author {
                receipt.at = receipt.at.max(input.at);
                existing = true;
                break;
            }
        }
        if !existing {
            commands.spawn((
                Name::new("Editor file write receipt"),
                FileId(input.path),
                WrittenAt {
                    at: input.at,
                    author: input.author,
                },
            ));
        }
    }
}

fn expire(receipts: Query<(Entity, &WrittenAt)>, mut commands: Commands) {
    for (entity, receipt) in &receipts {
        if receipt.at.elapsed() >= Duration::from_secs(2) {
            commands.entity(entity).despawn();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::edit::EditCommand;
    use super::super::editing::{ClipboardHandle, EditExecutionPlugin, EditRequest};
    use super::super::editor::FileView;
    use super::super::file_lifecycle::{FileLifecyclePlugin, FileLoadTask};
    use super::super::viewport::FileViewport;
    use super::super::workspace_edit::WorkspaceEditPlugin;
    use super::*;
    use bevy_cef::prelude::Browsers;
    use vmux_ecs::watch::{FileWatchEvent, FileWatchEventKind};

    #[test]
    fn lsp_edits_commit_with_the_file_watch_and_document_pipeline_installed() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("file.txt");
        std::fs::write(&path, "one two three\n").unwrap();
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            FileLifecyclePlugin,
            EditExecutionPlugin,
            WorkspaceEditPlugin,
            crate::lsp::server_request::ServerRequestPlugin,
            vmux_lsp::LspPlugin,
            crate::lsp::manager::ManagerPlugin,
        ))
        .insert_resource(crate::EditorSettings::default())
        .insert_non_send(Browsers::default())
        .insert_resource(ClipboardHandle(false))
        .add_message::<crate::lsp::manager_page::PackageInstallRequest>();
        app.add_plugins(crate::lsp::registry::RegistryPlugin);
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
        let mut receipts = app.world_mut().query::<(&FileId, &WrittenAt)>();
        assert!(receipts.iter(app.world()).any(|(file, receipt)| {
            file.0 == canonical
                && receipt.at.elapsed() < Duration::from_secs(2)
                && (receipt.author.is_none() || receipt.author == Some(Entity::PLACEHOLDER))
        }));
    }

    #[cfg(unix)]
    #[test]
    fn completed_write_keeps_its_identity_when_the_path_becomes_a_symlink() {
        let directory = tempfile::tempdir().unwrap();
        let written = directory.path().join("written.txt");
        let target = directory.path().join("target.txt");
        std::fs::write(&written, "saved").unwrap();
        std::fs::write(&target, "external").unwrap();
        let identity = written.canonicalize().unwrap();
        let mut app = App::new();
        app.add_plugins(FileWritesPlugin);
        app.world_mut()
            .non_send_mut::<SelfWrites>()
            .0
            .insert(identity.clone(), Instant::now());
        std::fs::remove_file(&written).unwrap();
        std::os::unix::fs::symlink(&target, &written).unwrap();
        app.update();
        let mut receipts = app.world_mut().query::<&FileId>();
        let paths: Vec<_> = receipts
            .iter(app.world())
            .map(|file| file.0.clone())
            .collect();
        assert_eq!(paths, [identity]);
        assert_ne!(paths[0], target.canonicalize().unwrap());
        assert_eq!(std::fs::read_to_string(target).unwrap(), "external");
    }

    #[test]
    fn out_of_order_writes_reuse_a_recent_receipt_until_it_expires() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("file.txt");
        let mut app = App::new();
        app.add_plugins(FileWritesPlugin);
        for text in ["first", "latest"] {
            std::fs::write(&path, text).unwrap();
            app.world_mut()
                .non_send_mut::<SelfWrites>()
                .0
                .insert(path.canonicalize().unwrap(), Instant::now());
        }
        app.world_mut().non_send_mut::<SelfWrites>().0.insert(
            path.canonicalize().unwrap(),
            Instant::now() - Duration::from_secs(3),
        );
        app.update();
        let receipts: Vec<_> = app
            .world_mut()
            .query::<(Entity, &FileId, &WrittenAt)>()
            .iter(app.world())
            .map(|(entity, file, _)| (entity, file.0.clone()))
            .collect();
        assert_eq!(receipts.len(), 1);
        assert_eq!(receipts[0].1, path.canonicalize().unwrap());
        app.world_mut().non_send_mut::<SelfWrites>().0.insert(
            path.canonicalize().unwrap(),
            Instant::now() - Duration::from_secs(3),
        );
        app.update();
        assert!(app.world().get_entity(receipts[0].0).is_ok());
        app.world_mut()
            .get_mut::<WrittenAt>(receipts[0].0)
            .unwrap()
            .at = Instant::now() - Duration::from_secs(3);
        app.update();
        assert!(app.world().get_entity(receipts[0].0).is_err());
        assert_eq!(std::fs::read_to_string(path).unwrap(), "latest");
    }

    #[test]
    fn editor_save_suppresses_its_callback_and_expiry_allows_an_external_reload() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("file.txt");
        std::fs::write(&path, "original\n").unwrap();
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::OperationPlugin,
            vmux_job::JobsPlugin,
            FileLifecyclePlugin,
            EditExecutionPlugin,
        ))
        .insert_non_send(Browsers::default())
        .insert_resource(ClipboardHandle(false));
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
        let receipts: Vec<_> = app
            .world_mut()
            .query_filtered::<Entity, With<WrittenAt>>()
            .iter(app.world())
            .collect();
        assert_eq!(receipts.len(), 1);
        app.world_mut()
            .get_mut::<WrittenAt>(receipts[0])
            .unwrap()
            .at = Instant::now() - Duration::from_secs(3);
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
