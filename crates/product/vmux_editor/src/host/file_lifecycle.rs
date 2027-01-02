use std::collections::HashSet;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::schedule::ApplyDeferred;
use vmux_api::media::{MediaKind, MediaPath};
use vmux_cef::prelude::{Browsers, can_emit_to};
use vmux_contract::event::*;
use vmux_ecs::time::{Clock, Instant};
use vmux_ecs::watch::{FileWatchBatch, FileWatchReconciled, WatchSuppression};
use vmux_ecs::{Dirty, UiPageReady};

use super::directory::DirectoryPath;
use super::editor::{EditReadOnly, EditorBundle, FileView, FileViewPath};
use super::explorer::{ExplorerState, OutlineRows};
pub(super) use super::file_loading::FileLoadTask;
use super::file_loading::FileLoadingPlugin;
use super::file_watch::{EditorFileWatchPlugin, Watch as EditorWatch};
use super::note::NoteSent;
use super::status::{FileInitialMetaSent, FileKeymapSent, FileThemeSent, FileViewModeSent};
use crate::lsp::manager::{DiagSent, LintRan, LspStatusSent};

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

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct FileWriteSet;

impl Plugin for FileLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((EditorFileWatchPlugin, FileLoadingPlugin))
            .configure_sets(Update, FileWriteSet.before(FileChangesSet))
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

impl From<(LoadFailure, String)> for FileBuffer {
    fn from((reason, message): (LoadFailure, String)) -> Self {
        let marker = match reason {
            LoadFailure::Fatal => LoadFailure::FATAL,
            LoadFailure::Undecodable => LoadFailure::UNDECODABLE,
        };
        Self {
            language: format!("{marker}{message}"),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum LoadFailure {
    Fatal,
    Undecodable,
}

impl LoadFailure {
    pub(super) const FATAL: &'static str = "__error__:";
    pub(super) const UNDECODABLE: &'static str = "__undecodable__:";
}

impl TryFrom<&str> for LoadFailure {
    type Error = ();

    fn try_from(language: &str) -> Result<Self, Self::Error> {
        if language.starts_with(Self::UNDECODABLE) {
            return Ok(Self::Undecodable);
        }
        if language.starts_with(Self::FATAL) {
            return Ok(Self::Fatal);
        }
        Err(())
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
        .remove::<LspStatusSent>()
        .remove::<DiagSent>()
        .insert(Dirty::<ExplorerState>::default());
    if vmux_markdown::Parser::try_from(&file.path).is_ok() {
        commands
            .entity(entity)
            .insert(Dirty::<OutlineRows>::default());
    }
}

fn drain_file_changes(
    mut batches: MessageReader<FileWatchBatch>,
    mut reconciled: MessageReader<FileWatchReconciled>,
    editor_watches: Query<(), With<EditorWatch>>,
    clock: Option<Res<Clock>>,
    suppressions: Query<&WatchSuppression>,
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
    let now = clock.as_deref().map(Instant::from);
    for (entity, file, missing) in &views {
        let path = PathBuf::from(vmux_path::PathIdentity::resolve(&file.path));
        let self_written = now.is_some_and(|now| {
            suppressions.iter().any(|entry| {
                entry.path == path
                    && entry.expires_at > now
                    && (entry.author.is_none() || entry.author == Some(entity))
            })
        });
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
            .is_some_and(|browsers| can_emit_to(browsers, &entity));

        if file.path.is_dir() {
            let entries = Vec::try_from(DirectoryPath(&file.path)).unwrap_or_default();
            commands
                .entity(entity)
                .insert(FileDir { entries })
                .remove::<FileInitialMetaSent>();
            continue;
        }

        let path_lossy = file.path.to_string_lossy();
        if let Ok(kind) = MediaKind::try_from(path_lossy.as_ref()) {
            if ready {
                let mime = Option::<&str>::from(MediaPath(path_lossy.as_ref()))
                    .unwrap_or("application/octet-stream")
                    .to_string();
                let nonce = SystemTime::now()
                    .duration_since(UNIX_EPOCH)
                    .map(|duration| duration.as_millis())
                    .unwrap_or(0);
                let url = format!(
                    "{}?vmux-raw=1&v={nonce}",
                    String::from(FileViewPath(&file.path))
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
            .remove::<EditorBundle>()
            .remove::<vmux_git::DiffSource>()
            .remove::<FileBuffer>()
            .remove::<FileLoadTask>()
            .remove::<FileInitialMetaSent>()
            .remove::<LintRan>();
        if let Some(lsp_changes) = lsp_changes.as_mut() {
            lsp_changes.write(vmux_lsp::CloseDocument {
                owner: entity,
                path: file.path.clone(),
            });
        }
    }
}

#[cfg(test)]
mod tests;
