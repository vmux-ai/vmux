use crate::host::editor::EditReadOnly;
use std::collections::HashSet;
use std::path::PathBuf;
use vmux_cef::prelude::Browsers;
use vmux_ecs::UiPageReady;

use bevy_app::prelude::*;
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
use bevy_ecs::prelude::{Changed, Commands};
use bevy_ecs::schedule::ApplyDeferred;
use vmux_contract::event::*;
use vmux_ecs::watch::{FileWatchBatch, FileWatchReconciled, WatchSuppressions};

use super::editor::FileView;
use super::explorer::{OpenEditorsDirty, OutlineDirty};
pub(super) use super::file_loading::FileLoadTask;
use super::file_watch::{EditorFileWatchPlugin, Watch as EditorWatch};
use super::file_writes::FileWritesPlugin;
#[cfg(test)]
pub(super) use super::file_writes::SelfWrites;
use super::markdown::ParsedNote;
use super::note::NoteSent;
use super::status::{FileInitialMetaSent, FileKeymapSent, FileThemeSent, FileViewModeSent};

pub(super) struct FileLifecyclePlugin;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct EditorFileLoadedSet;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct FileChangesSet;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum FileChangesPhase {
    SyncGit,
    ApplyGit,
    Reload,
}

impl Plugin for FileLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            EditorFileWatchPlugin,
            FileWritesPlugin,
            super::file_loading::FileLoadingPlugin,
        ))
        .init_resource::<GitDocumentSequence>()
        .add_message::<ExplorerDirsChanged>()
        .configure_sets(
            Update,
            (
                FileChangesPhase::SyncGit,
                FileChangesPhase::ApplyGit,
                FileChangesPhase::Reload,
            )
                .chain()
                .in_set(FileChangesSet),
        )
        .add_systems(Update, sync_file_git.in_set(FileChangesPhase::SyncGit))
        .add_systems(Update, ApplyDeferred.in_set(FileChangesPhase::ApplyGit))
        .add_systems(
            Update,
            (
                publish_file_git_state,
                drain_file_changes,
                reload_changed_files,
            )
                .chain()
                .in_set(FileChangesPhase::Reload),
        )
        .add_observer(reset_sent);
    }
}

#[derive(Resource, Default)]
struct GitDocumentSequence(u64);

fn sync_file_git(
    views: Populated<(Entity, &FileView), Or<(Added<FileView>, Changed<FileView>)>>,
    mut documents: ResMut<GitDocumentSequence>,
    mut commands: Commands,
) {
    for (entity, view) in &views {
        documents.0 = documents.0.wrapping_add(1).max(1);
        let document = documents.0;
        commands
            .entity(entity)
            .remove::<vmux_git::FileGit>()
            .insert(vmux_git::FileGit::from((&view.path, document)));
    }
}

fn publish_file_git_state(
    files: Query<(Entity, &vmux_git::FileGit), Changed<vmux_git::FileGit>>,
    pages: Query<(), With<vmux_contract::FileUiStateUpdates>>,
    mut commands: Commands,
) {
    for (entity, file) in &files {
        if pages.contains(entity) {
            commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                entity,
                &file.state,
            ));
        }
    }
}

#[derive(Component, Clone, Debug)]
pub struct FileBuffer {
    pub language: String,
}

impl FileBuffer {
    pub(super) fn failed(reason: LoadFailure, message: String) -> Self {
        Self {
            language: format!("{}{message}", reason.marker()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum LoadFailure {
    Fatal,
    Undecodable,
}

impl LoadFailure {
    const FATAL: &'static str = "__error__:";
    const UNDECODABLE: &'static str = "__undecodable__:";

    fn marker(self) -> &'static str {
        match self {
            Self::Fatal => Self::FATAL,
            Self::Undecodable => Self::UNDECODABLE,
        }
    }

    pub(super) fn parse(language: &str) -> Option<(Self, &str)> {
        if let Some(message) = language.strip_prefix(Self::UNDECODABLE) {
            return Some((Self::Undecodable, message));
        }
        let message = language.strip_prefix(Self::FATAL)?;
        Some((Self::Fatal, message))
    }
}

#[derive(Component, Clone, Debug)]
pub struct FileDir {
    pub entries: Vec<FileDirEntry>,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct FileReloadRequested;

#[derive(Component, Clone)]
pub(super) struct ForcedEncoding {
    pub(super) path: PathBuf,
    pub(super) encoding: FileEncoding,
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct MissingFileView;

fn reset_sent(trigger: On<UiPageReady>, file_views: Query<&FileView>, mut commands: Commands) {
    let entity = trigger.event().page;
    let Ok(file) = file_views.get(entity) else {
        return;
    };
    commands
        .entity(entity)
        .remove::<FileInitialMetaSent>()
        .remove::<FileThemeSent>()
        .remove::<FileViewModeSent>()
        .remove::<FileKeymapSent>()
        .remove::<NoteSent>()
        .remove::<crate::lsp::manager::LspStatusSent>()
        .remove::<crate::lsp::manager::DiagSent>()
        .insert(OpenEditorsDirty);
    if ParsedNote::supports(&file.path) {
        commands.entity(entity).insert(OutlineDirty);
    }
}

fn drain_file_changes(
    mut batches: MessageReader<FileWatchBatch>,
    mut reconciled: MessageReader<FileWatchReconciled>,
    editor_watches: Query<(), With<EditorWatch>>,
    suppressions: WatchSuppressions,
    views: Query<(Entity, &FileView, Has<MissingFileView>)>,
    mut explorer_dirs: MessageWriter<ExplorerDirsChanged>,
    mut commands: Commands,
) {
    let mut changed = HashSet::new();
    for batch in batches.read() {
        if !editor_watches.contains(batch.watcher) {
            continue;
        }
        for (path, _) in &batch.changes {
            changed.insert(path.clone());
        }
    }
    let mut reconciled_dirs = HashSet::new();
    for directory in reconciled.read() {
        reconciled_dirs.insert(directory.path.clone());
    }
    if changed.is_empty() && reconciled_dirs.is_empty() {
        return;
    }
    for (entity, file, missing) in &views {
        let path = PathBuf::from(vmux_path::PathIdentity::resolve(&file.path));
        let self_written = suppressions.is_suppressed_for(entity, &path);
        let ancestor_changed = missing
            && (changed.iter().any(|changed| path.starts_with(changed))
                || reconciled_dirs
                    .iter()
                    .any(|directory| path.starts_with(directory)));
        if (changed.contains(&path) || ancestor_changed) && !self_written {
            commands.entity(entity).insert(FileReloadRequested);
        }
    }
    let mut changed_dirs = reconciled_dirs;
    for path in &changed {
        if let Some(parent) = path.parent() {
            changed_dirs.insert(PathBuf::from(vmux_path::PathIdentity::resolve(parent)));
        }
    }
    if !changed_dirs.is_empty() {
        explorer_dirs.write(ExplorerDirsChanged(changed_dirs));
    }
}

fn reload_changed_files(
    files: Populated<(Entity, &FileView, Option<EditReadOnly>), With<FileReloadRequested>>,
    browsers: Option<NonSend<Browsers>>,
    mut lsp_changes: Option<MessageWriter<vmux_lsp::CloseDocument>>,
    mut commands: Commands,
) {
    for (entity, file, edit) in &files {
        commands.entity(entity).remove::<FileReloadRequested>();
        let ready = browsers
            .as_deref()
            .is_some_and(|browsers| browsers.can_emit_to(&entity));

        if file.path.is_dir() {
            let entries = crate::host::directory::DirectoryPath(&file.path).read();
            commands
                .entity(entity)
                .insert(FileDir { entries })
                .remove::<FileInitialMetaSent>();
            continue;
        }

        if let Some(kind) = vmux_api::media::MediaKind::from_path(&file.path.to_string_lossy()) {
            if ready {
                let mime = vmux_api::media::MediaKind::mime(&file.path.to_string_lossy())
                    .unwrap_or("application/octet-stream")
                    .to_string();
                let nonce = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|duration| duration.as_millis())
                    .unwrap_or(0);
                let url = format!(
                    "{}&v={nonce}",
                    crate::host::editor::FileViewPath(&file.path).raw_media_url()
                );
                commands.trigger(vmux_contract::FileUiStateWrite::from_event(
                    entity,
                    &FileMediaEvent {
                        kind,
                        mime,
                        url,
                        abs_path: file.path.to_string_lossy().into_owned(),
                    },
                ));
            }
            continue;
        }

        if let Some(edit) = edit
            && edit.core.revision.dirty
        {
            continue;
        }
        commands
            .entity(entity)
            .remove::<crate::host::editor::EditorBundle>()
            .remove::<vmux_git::GitDiffSource>()
            .remove::<FileBuffer>()
            .remove::<FileLoadTask>()
            .remove::<FileInitialMetaSent>()
            .remove::<crate::lsp::manager::LintRan>();
        if let Some(lsp_changes) = lsp_changes.as_mut() {
            lsp_changes.write(vmux_lsp::CloseDocument {
                owner: entity,
                path: file.path.clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use vmux_ecs::watch::{FileWatchEvent, FileWatchEventKind};

    use super::*;
    use crate::host::viewport::FileViewport;

    impl FileView {
        fn test_app() -> App {
            let mut app = App::new();
            app.add_plugins((
                (
                    bevy_app::TaskPoolPlugin::default(),
                    bevy_time::TimePlugin,
                    vmux_job::JobsPlugin,
                ),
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
                    word_wrap: vmux_api::editor::WordWrap::default(),
                    word_wrap_column: 80,
                    scroll_revision: 0,
                },
            )
        }
    }

    #[test]
    fn missing_file_view_loads_when_file_is_created() {
        let temp = vmux_test::TestTempDir::new("vmux-ed-src-host-file-lifecycle").unwrap();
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

        std::fs::create_dir(&parent).unwrap();
        std::fs::write(&path, "created\n").unwrap();
        app.world_mut().write_message(FileWatchEvent::changed(
            vec![parent],
            FileWatchEventKind::Other,
        ));
        FileLoadTask::settle(&mut app, entity);

        assert_eq!(
            (crate::host::editor::Edit::read(app.world(), entity)
                .unwrap()
                .core
                .buffer)
                .rope
                .to_string(),
            "created\n"
        );
    }

    #[test]
    fn navigating_to_another_directory_reloads_its_entries() {
        let temp = vmux_test::TestTempDir::new("vmux-ed-src-host-file-lifecycle").unwrap();
        let first = temp.path().join("first");
        std::fs::create_dir(&first).unwrap();
        std::fs::write(first.join("first.txt"), "").unwrap();
        let second = temp.path().join("second");
        std::fs::create_dir(&second).unwrap();
        std::fs::write(second.join("second.txt"), "").unwrap();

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
            bevy_ecs::component::StorageType::SparseSet
        );
    }
}
