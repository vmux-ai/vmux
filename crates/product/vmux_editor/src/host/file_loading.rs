use std::io::ErrorKind;
use std::panic::{AssertUnwindSafe, catch_unwind};
#[cfg(test)]
use std::thread;
#[cfg(test)]
use std::time::{Duration, Instant};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::media::{MediaKind, MediaPath};
use vmux_ecs::{JobWake, OperationBundle, OperationState, OperationTarget};
use vmux_job::{JobSet, WorkerTaskFailed, WorkerTaskRunning};

use super::edit::highlight_cache::HighlightCache;
#[cfg(test)]
use super::editor::Edit;
use super::editor::{Editor, EditorBundle, FileDocumentRevision, FileView};
use super::explorer::OutlineRows;
pub(super) use super::file_jobs::FileLoadTask;
use super::file_jobs::{
    ActiveLoad, Bytes, BytesOutcome, Directory, DirectoryOutcome, Encoding, Failed, FileJobsPlugin,
    Heavy, Inspect, InspectOutcome, Load, LoadOperation, LoadView, Metadata, Missing, OutcomeRow,
    ReadText, Source, Text,
};
use super::file_lifecycle::{
    EditorFileLoadedSet, FileBuffer, FileChangesSet, FileDir, ForcedEncoding, LoadFailure,
    MissingFileView,
};
use super::fold::{FoldRegionsUpdated, FoldView};
use super::highlight::{HighlightScheme, Highlighter};
use super::keymap::{EditorKeymap, KeymapConfig};
use super::media::FileMedia;
use super::note::NoteSent;
use super::parked_edits::{Parked, ParkedBuffer, RestoreParkedBuffer, SelectedParkedBuffer};
use crate::edit::EditMode;
use crate::encoding::DecodedText;
use crate::keymap::vim::VimKeymap;
use crate::rope::LineCount;

#[derive(SystemSet, Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum LoadApplyPhase {
    Inspect,
    Commit,
}

pub(super) struct FileLoadingPlugin;

impl Plugin for FileLoadingPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((vmux_ecs::WinitWakePlugin, FileJobsPlugin))
            .add_message::<Failed>()
            .configure_sets(
                Update,
                (LoadApplyPhase::Inspect, LoadApplyPhase::Commit)
                    .chain()
                    .in_set(JobSet::Apply)
                    .in_set(EditorFileLoadedSet),
            )
            .add_systems(
                Update,
                (cancel, accept)
                    .chain()
                    .after(FileChangesSet)
                    .before(JobSet::Submit),
            )
            .add_systems(
                Update,
                (inspected, classify, prepare)
                    .chain()
                    .in_set(LoadApplyPhase::Inspect),
            )
            .add_systems(
                Update,
                (listed, read, loaded, failed)
                    .chain()
                    .in_set(LoadApplyPhase::Commit),
            )
            .add_systems(PostUpdate, cancel.before(JobSet::Cleanup));
    }
}

#[cfg(test)]
impl FileLoadTask {
    pub(super) fn settle(app: &mut App, entity: Entity) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            app.update();
            let world = app.world();
            let loaded = world.get::<FileLoadTask>(entity).is_none()
                && (world.get::<FileBuffer>(entity).is_some()
                    || world.get::<FileDir>(entity).is_some()
                    || world.get::<FileMedia>(entity).is_some()
                    || Edit::read(world, entity).is_some());
            if loaded {
                return;
            }
            assert!(Instant::now() < deadline, "file load did not settle");
            thread::yield_now();
        }
    }
}

fn accept(
    files: Populated<
        (
            Entity,
            &FileView,
            Option<&ForcedEncoding>,
            Option<&Children>,
        ),
        (
            Without<FileBuffer>,
            Without<FileDir>,
            Without<FileMedia>,
            Without<Editor>,
            Without<FileLoadTask>,
        ),
    >,
    settings: Query<&crate::EditorSettings>,
    parked: Query<ParkedBuffer, With<Parked>>,
    mut commands: Commands,
) {
    let keymap = KeymapConfig::from(settings.iter().next());
    for (entity, file, forced, children) in &files {
        let encoding =
            forced.and_then(|encoding| (encoding.path == file.path).then_some(encoding.encoding));
        let path = &file.path;
        if encoding.is_none() {
            match SelectedParkedBuffer::from((children, path.as_path(), &parked)).0 {
                Ok(Some(parked_entity)) => {
                    commands.queue(RestoreParkedBuffer {
                        owner: entity,
                        entity: parked_entity,
                        keymap: EditorKeymap(keymap.kind),
                    });
                    commands.entity(entity).remove::<MissingFileView>();
                    if vmux_markdown::Parser::try_from(path).is_ok() {
                        commands
                            .entity(entity)
                            .remove::<NoteSent>()
                            .insert(vmux_ecs::Dirty::<OutlineRows>::default());
                    }
                    continue;
                }
                Err(stale) => {
                    commands.entity(stale).despawn();
                }
                Ok(None) => {}
            }
        }
        let operation = commands
            .spawn((
                OperationBundle::named("editor.file.load").running(),
                Name::new("Load editor file"),
                Load,
                Source(path.clone()),
                OperationTarget::new(entity),
            ))
            .id();
        if let Some(encoding) = encoding {
            commands.entity(operation).insert(Encoding(encoding));
        }
        commands.spawn((
            OperationBundle::named("editor.file.inspect"),
            Name::new("Inspect editor file"),
            ChildOf(operation),
            Inspect { path: path.clone() },
        ));
        commands.entity(entity).insert(FileLoadTask { operation });
    }
}

fn cancel(
    operations: Populated<(Entity, &Source, &OperationState, Option<&OperationTarget>), With<Load>>,
    running: Query<
        &ChildOf,
        Or<(
            With<WorkerTaskRunning<InspectOutcome>>,
            With<WorkerTaskRunning<DirectoryOutcome>>,
            With<WorkerTaskRunning<BytesOutcome>>,
        )>,
    >,
    views: Query<(&FileView, &FileLoadTask)>,
    mut commands: Commands,
) {
    for (operation, source, state, target) in &operations {
        let current = matches!(state, OperationState::Pending | OperationState::Running)
            && target.is_some_and(|target| {
                views.get(target.entity()).is_ok_and(|(view, pending)| {
                    pending.operation == operation && view.path == source.0
                })
            });
        if current {
            continue;
        }
        if let Some(target) = target
            && let Ok((view, pending)) = views.get(target.entity())
            && pending.operation == operation
        {
            if !matches!(state, OperationState::Pending | OperationState::Running)
                && source.0 == view.path
            {
                let message = match state {
                    OperationState::Canceled => "file loading canceled",
                    _ => "file loading stopped before content publication",
                };
                commands
                    .entity(target.entity())
                    .insert(FileBuffer::from((LoadFailure::Fatal, message.into())))
                    .remove::<MissingFileView>();
            }
            commands.entity(target.entity()).remove::<FileLoadTask>();
        }
        if running.iter().any(|parent| parent.parent() == operation) {
            commands.entity(operation).insert(OperationState::Canceled);
            continue;
        }
        commands.entity(operation).despawn();
    }
}

fn inspected(
    jobs: Populated<
        OutcomeRow<InspectOutcome>,
        Or<(With<InspectOutcome>, With<WorkerTaskFailed<InspectOutcome>>)>,
    >,
    operations: Query<LoadOperation, With<Load>>,
    views: Query<LoadView>,
    mut commands: Commands,
) {
    for row in &jobs {
        let op = row.parent.parent();
        commands.entity(row.job).despawn();
        if ActiveLoad::from((op, &operations, &views)).0.is_none() {
            continue;
        }
        let metadata = match (row.outcome, row.failed) {
            (Some(outcome), _) => outcome.0.as_ref().cloned().map_err(|e| e.to_string()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands.entity(op).insert(Metadata(metadata));
        if matches!(row.outcome, Some(InspectOutcome(Err(e))) if e.kind() == ErrorKind::NotFound) {
            commands.entity(op).insert(Missing);
        }
    }
}

fn classify(
    inspected: Populated<(Entity, &Metadata), Without<ReadText>>,
    operations: Query<LoadOperation, With<Load>>,
    views: Query<LoadView>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (op, metadata) in &inspected {
        let Some((view, path, _)) = ActiveLoad::from((op, &operations, &views)).0 else {
            continue;
        };
        if metadata.0.as_ref().is_ok_and(|m| m.is_dir()) {
            commands.spawn((
                OperationBundle::named("editor.file.directory"),
                Name::new("Read editor directory"),
                ChildOf(op),
                Directory {
                    path: path.to_path_buf(),
                },
            ));
            commands.entity(op).remove::<Metadata>();
            if let Some(wake) = &wake {
                let _ = catch_unwind(AssertUnwindSafe(|| wake.0.wake_by_ref()));
            }
        } else if metadata.0.as_ref().is_ok_and(|m| m.is_file())
            && let Ok(kind) = MediaKind::try_from(path.to_string_lossy().as_ref())
        {
            let path_lossy = path.to_string_lossy();
            let mime = Option::<&str>::from(MediaPath(path_lossy.as_ref()))
                .unwrap_or("application/octet-stream")
                .to_string();
            commands
                .entity(view)
                .insert(FileMedia { kind, mime })
                .remove::<(FileLoadTask, MissingFileView)>();
            commands.entity(op).despawn();
        } else {
            commands.entity(op).insert(ReadText);
        }
    }
}

fn prepare(
    inspected: Populated<(Entity, &Metadata, Has<Missing>), With<ReadText>>,
    operations: Query<LoadOperation, With<Load>>,
    views: Query<LoadView>,
    wake: Option<Res<JobWake>>,
    mut failures: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for (op, metadata, missing) in &inspected {
        let Some((_, path, _)) = ActiveLoad::from((op, &operations, &views)).0 else {
            continue;
        };
        commands.entity(op).remove::<(Metadata, ReadText)>();
        let size = match &metadata.0 {
            Ok(m) if !m.is_file() => {
                let msg = format!("cannot open {}: not a regular file", path.display());
                failures.write(Failed(op, LoadFailure::Fatal, msg, false));
                continue;
            }
            Ok(m) => m.len(),
            Err(error) => {
                let msg = format!("cannot open {}: {error}", path.display());
                failures.write(Failed(op, LoadFailure::Fatal, msg, missing));
                continue;
            }
        };
        if size > Highlighter::MAX_VIEW_BYTES {
            let msg = format!(
                "file too large ({size} bytes, max {})",
                Highlighter::MAX_VIEW_BYTES
            );
            failures.write(Failed(op, LoadFailure::Fatal, msg, false));
            continue;
        }
        if size > Highlighter::MAX_HIGHLIGHT_BYTES {
            commands.entity(op).insert(Heavy);
        }
        commands.spawn((
            OperationBundle::named("editor.file.bytes"),
            Name::new("Read editor file bytes"),
            ChildOf(op),
            Bytes {
                path: path.to_path_buf(),
                maximum: Highlighter::MAX_VIEW_BYTES,
            },
        ));
        if let Some(wake) = &wake {
            let _ = catch_unwind(AssertUnwindSafe(|| wake.0.wake_by_ref()));
        }
    }
}

fn listed(
    jobs: Populated<
        OutcomeRow<DirectoryOutcome>,
        Or<(
            With<DirectoryOutcome>,
            With<WorkerTaskFailed<DirectoryOutcome>>,
        )>,
    >,
    operations: Query<LoadOperation, With<Load>>,
    views: Query<LoadView>,
    mut failures: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for row in &jobs {
        let op = row.parent.parent();
        commands.entity(row.job).despawn();
        let Some((view, _, _)) = ActiveLoad::from((op, &operations, &views)).0 else {
            continue;
        };
        let mut entries = match (row.outcome, row.failed) {
            (Some(DirectoryOutcome(Ok(entries))), _) => entries.clone(),
            (Some(DirectoryOutcome(Err(_))), _) => Vec::new(),
            (None, Some(failed)) => {
                failures.write(Failed(
                    op,
                    LoadFailure::Fatal,
                    failed.error.to_string(),
                    false,
                ));
                continue;
            }
            (None, None) => continue,
        };
        entries.sort_by(|left, right| {
            right
                .is_dir
                .cmp(&left.is_dir)
                .then(left.name.to_lowercase().cmp(&right.name.to_lowercase()))
        });
        commands
            .entity(view)
            .insert(FileDir { entries })
            .remove::<(FileLoadTask, MissingFileView)>();
        commands.entity(op).despawn();
    }
}

fn read(
    jobs: Populated<
        OutcomeRow<BytesOutcome>,
        Or<(With<BytesOutcome>, With<WorkerTaskFailed<BytesOutcome>>)>,
    >,
    operations: Query<LoadOperation, With<Load>>,
    views: Query<LoadView>,
    mut failures: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for row in &jobs {
        let op = row.parent.parent();
        commands.entity(row.job).despawn();
        let Some((_, path, encoding)) = ActiveLoad::from((op, &operations, &views)).0 else {
            continue;
        };
        let bytes = match (row.outcome, row.failed) {
            (Some(outcome), _) => outcome.0.as_ref().map_err(|error| error.to_string()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        let bytes = match bytes {
            Ok(bytes) => bytes,
            Err(error) => {
                let missing = matches!(row.outcome, Some(BytesOutcome(Err(e))) if e.kind() == ErrorKind::NotFound);
                let msg = format!("cannot read {}: {error}", path.display());
                failures.write(Failed(op, LoadFailure::Fatal, msg, missing));
                continue;
            }
        };
        let decoded = match encoding {
            Some(encoding) => DecodedText::from((bytes.as_slice(), encoding)),
            None => match DecodedText::try_from(bytes.as_slice()) {
                Ok(decoded) => decoded,
                Err(()) => {
                    let msg = format!("not a text file: {}", path.display());
                    failures.write(Failed(op, LoadFailure::Undecodable, msg, false));
                    continue;
                }
            },
        };
        commands.entity(op).insert(Text(decoded));
    }
}

fn loaded(
    texts: Populated<(Entity, &Text, Has<Heavy>)>,
    operations: Query<LoadOperation, With<Load>>,
    views: Query<LoadView>,
    settings: Query<&crate::EditorSettings>,
    schemes: Query<&HighlightScheme>,
    mut revisions: Query<&mut FileDocumentRevision>,
    mut commands: Commands,
) {
    let keymap = KeymapConfig::from(settings.iter().next());
    let dark = schemes.iter().next().is_none_or(|scheme| scheme.dark);
    for (op, text, heavy) in &texts {
        let Some((view, path, _)) = ActiveLoad::from((op, &operations, &views)).0 else {
            continue;
        };
        if let Ok(mut revision) = revisions.get_mut(view) {
            revision.0 = revision.0.wrapping_add(1).max(1);
        }
        let highlight = HighlightCache::from((path, dark, heavy));
        let mut core = crate::edit::Document::from((
            path.to_path_buf(),
            highlight.language.clone(),
            text.0.text.as_str(),
            EditMode::from(&keymap),
        ));
        core.input = VimKeymap::from(&keymap);
        core.buffer.encoding = text.0.encoding;
        let mut folds = crate::fold::FoldState::default();
        if !heavy {
            let _ = FoldRegionsUpdated::from((&mut folds, &core.buffer.rope));
        }
        core.viewport.fold_view =
            FoldView::from((&folds, LineCount::from(&core.buffer.rope).0 as u32));
        let editor_keymap = EditorKeymap(keymap.kind);
        commands
            .entity(view)
            .insert((
                EditorBundle::from((core, highlight, folds)),
                editor_keymap,
                vmux_git::DiffSource {
                    content: text.0.text.clone(),
                    dirty: false,
                },
            ))
            .remove::<(FileLoadTask, MissingFileView)>();
        if vmux_markdown::Parser::try_from(path).is_ok() {
            commands
                .entity(view)
                .remove::<NoteSent>()
                .insert(vmux_ecs::Dirty::<OutlineRows>::default());
        }
        commands.entity(op).despawn();
    }
}

fn failed(
    mut failures: PopulatedMessageReader<Failed>,
    operations: Query<LoadOperation, With<Load>>,
    views: Query<LoadView>,
    mut commands: Commands,
) {
    for Failed(op, reason, message, missing) in failures.read() {
        let Some((view, _, _)) = ActiveLoad::from((*op, &operations, &views)).0 else {
            continue;
        };
        commands
            .entity(view)
            .insert(FileBuffer::from((*reason, message.clone())))
            .remove::<FileLoadTask>();
        if *missing {
            commands.entity(view).insert(MissingFileView);
        } else {
            commands.entity(view).remove::<MissingFileView>();
        }
        commands.entity(*op).despawn();
    }
}

#[cfg(test)]
mod tests;
