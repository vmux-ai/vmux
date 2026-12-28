use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use vmux_contract::event::FileEncoding;
use vmux_ecs::{JobWake, OperationBundle, OperationState, OperationTarget};
use vmux_job::{BlockingTaskFailed, BlockingTaskRunning, JobSet};

use super::edit::highlight_cache::HighlightCache;
use super::editor::{Editor, EditorBundle, FileDocumentRevision, FileView};
use super::explorer::OutlineRows;
use super::file_jobs::{
    Bytes, BytesOutcome, Directory, DirectoryOutcome, FileJobsPlugin, Inspect, InspectOutcome,
};
use super::file_lifecycle::{
    EditorFileLoadedSet, FileBuffer, FileChangesSet, FileDir, ForcedEncoding, LoadFailure,
    MissingFileView,
};
use super::fold::{FoldRegionsUpdated, FoldView};
use super::highlight::{HighlightScheme, Highlighter};
use super::keymap::{EditorKeymap, KeymapConfig};
use super::markdown::ParsedNote;
use super::media::FileMedia;
use super::note::NoteSent;
use super::parked_edits::Buffers;
use crate::encoding::DecodedText;
use crate::rope::LineCount;

pub(super) struct FileLoadingPlugin;

impl Plugin for FileLoadingPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((vmux_runner::WinitWakePlugin, FileJobsPlugin))
            .add_message::<Failed>()
            .add_systems(
                Update,
                (cancel, accept)
                    .chain()
                    .after(FileChangesSet)
                    .before(JobSet::Submit),
            )
            .add_systems(
                Update,
                (inspected, classify, prepare, listed, read, loaded, failed)
                    .chain()
                    .in_set(JobSet::Apply)
                    .in_set(EditorFileLoadedSet),
            )
            .add_systems(PostUpdate, cancel.before(JobSet::Cleanup));
    }
}

#[derive(Component)]
pub(super) struct FileLoadTask {
    operation: Entity,
}

#[cfg(test)]
impl FileLoadTask {
    pub(super) fn settle(app: &mut App, entity: Entity) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        loop {
            app.update();
            let world = app.world();
            let loaded = world.get::<FileLoadTask>(entity).is_none()
                && (world.get::<FileBuffer>(entity).is_some()
                    || world.get::<FileDir>(entity).is_some()
                    || world.get::<FileMedia>(entity).is_some()
                    || crate::host::editor::Edit::read(world, entity).is_some());
            if loaded {
                return;
            }
            assert!(
                std::time::Instant::now() < deadline,
                "file load did not settle"
            );
            std::thread::yield_now();
        }
    }
}

#[derive(Component)]
struct Load;

#[derive(Component)]
struct Source(PathBuf);

#[derive(Component)]
struct Encoding(FileEncoding);

#[derive(Component)]
struct Heavy;

#[derive(Component)]
struct Metadata(Result<std::fs::Metadata, String>);

#[derive(Component)]
struct Missing;

#[derive(Component)]
struct ReadText;

#[derive(Component)]
struct Text(DecodedText);

#[derive(Message)]
struct Failed(Entity, LoadFailure, String, bool);

type LoadOperationRow = (
    &'static Source,
    &'static OperationTarget,
    Option<&'static Encoding>,
    &'static OperationState,
);
type LoadViewRow = (&'static FileView, &'static FileLoadTask);

struct ActiveLoad<'a>(Option<(Entity, &'a Path, Option<FileEncoding>)>);

impl<'a>
    From<(
        Entity,
        &'a Query<'_, '_, LoadOperationRow, With<Load>>,
        &'a Query<'_, '_, LoadViewRow>,
    )> for ActiveLoad<'a>
{
    fn from(
        (operation, operations, views): (
            Entity,
            &'a Query<'_, '_, LoadOperationRow, With<Load>>,
            &'a Query<'_, '_, LoadViewRow>,
        ),
    ) -> Self {
        let Ok((source, target, encoding, state)) = operations.get(operation) else {
            return Self(None);
        };
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            return Self(None);
        }
        let Ok((view, pending)) = views.get(target.entity()) else {
            return Self(None);
        };
        if pending.operation != operation || view.path != source.0 {
            return Self(None);
        }
        Self(Some((target.entity(), &source.0, encoding.map(|e| e.0))))
    }
}

fn accept(
    files: Populated<
        (Entity, &FileView, Option<&ForcedEncoding>),
        (
            Without<FileBuffer>,
            Without<FileDir>,
            Without<FileMedia>,
            Without<Editor>,
            Without<FileLoadTask>,
        ),
    >,
    settings: Query<&crate::EditorSettings>,
    mut buffers: Buffers,
    mut commands: Commands,
) {
    let keymap = KeymapConfig::resolve(settings.iter().next());
    for (entity, file, forced) in &files {
        let encoding =
            forced.and_then(|encoding| (encoding.path == file.path).then_some(encoding.encoding));
        let path = &file.path;
        if encoding.is_none() && buffers.resume(entity, path, keymap.keymap()) {
            commands.entity(entity).remove::<MissingFileView>();
            if ParsedNote::supports(path) {
                commands
                    .entity(entity)
                    .remove::<NoteSent>()
                    .insert(vmux_ecs::Dirty::<OutlineRows>::new());
            }
            continue;
        }
        let operation = commands
            .spawn((
                OperationBundle::try_new("editor.file.load")
                    .unwrap()
                    .running(),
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
            OperationBundle::try_new("editor.file.inspect").unwrap(),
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
            With<BlockingTaskRunning<InspectOutcome>>,
            With<BlockingTaskRunning<DirectoryOutcome>>,
            With<BlockingTaskRunning<BytesOutcome>>,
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
                    .insert(FileBuffer::failed(LoadFailure::Fatal, message.into()))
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

#[derive(QueryData)]
struct OutcomeRow<O: Component> {
    job: Entity,
    outcome: Option<&'static O>,
    failed: Option<&'static BlockingTaskFailed<O>>,
    parent: &'static ChildOf,
}

type OutcomeFilter<O> = Or<(With<O>, With<BlockingTaskFailed<O>>)>;

fn inspected(
    jobs: Populated<OutcomeRow<InspectOutcome>, OutcomeFilter<InspectOutcome>>,
    operations: Query<LoadOperationRow, With<Load>>,
    views: Query<LoadViewRow>,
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
        if matches!(row.outcome, Some(InspectOutcome(Err(e))) if e.kind() == std::io::ErrorKind::NotFound)
        {
            commands.entity(op).insert(Missing);
        }
    }
}

fn classify(
    inspected: Populated<(Entity, &Metadata), Without<ReadText>>,
    operations: Query<LoadOperationRow, With<Load>>,
    views: Query<LoadViewRow>,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (op, metadata) in &inspected {
        let Some((view, path, _)) = ActiveLoad::from((op, &operations, &views)).0 else {
            continue;
        };
        if metadata.0.as_ref().is_ok_and(|m| m.is_dir()) {
            commands.spawn((
                OperationBundle::try_new("editor.file.directory").unwrap(),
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
            && let Some(kind) = vmux_api::media::MediaKind::from_path(&path.to_string_lossy())
        {
            let mime = vmux_api::media::MediaKind::mime(&path.to_string_lossy())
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
    operations: Query<LoadOperationRow, With<Load>>,
    views: Query<LoadViewRow>,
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
            OperationBundle::try_new("editor.file.bytes").unwrap(),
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
    jobs: Populated<OutcomeRow<DirectoryOutcome>, OutcomeFilter<DirectoryOutcome>>,
    operations: Query<LoadOperationRow, With<Load>>,
    views: Query<LoadViewRow>,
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
    jobs: Populated<OutcomeRow<BytesOutcome>, OutcomeFilter<BytesOutcome>>,
    operations: Query<LoadOperationRow, With<Load>>,
    views: Query<LoadViewRow>,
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
                let missing = matches!(row.outcome, Some(BytesOutcome(Err(e))) if e.kind() == std::io::ErrorKind::NotFound);
                let msg = format!("cannot read {}: {error}", path.display());
                failures.write(Failed(op, LoadFailure::Fatal, msg, missing));
                continue;
            }
        };
        let decoded = match encoding {
            Some(encoding) => DecodedText::forced(bytes, encoding),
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
    operations: Query<LoadOperationRow, With<Load>>,
    views: Query<LoadViewRow>,
    settings: Query<&crate::EditorSettings>,
    schemes: Query<&HighlightScheme>,
    mut revisions: Query<&mut FileDocumentRevision>,
    mut commands: Commands,
) {
    let keymap = KeymapConfig::resolve(settings.iter().next());
    let dark = schemes.iter().next().is_none_or(|scheme| scheme.dark);
    for (op, text, heavy) in &texts {
        let Some((view, path, _)) = ActiveLoad::from((op, &operations, &views)).0 else {
            continue;
        };
        if let Ok(mut revision) = revisions.get_mut(view) {
            revision.0 = revision.0.wrapping_add(1).max(1);
        }
        let highlight = match heavy {
            true => HighlightCache::plain_with_scheme(path, dark),
            false => HighlightCache::new_with_scheme(path, dark),
        };
        let mut core = crate::edit::Document::new(
            path.to_path_buf(),
            highlight.language.clone(),
            &text.0.text,
            keymap.initial_mode(),
        );
        core.input = keymap.parser();
        core.buffer.encoding = text.0.encoding;
        let mut folds = crate::fold::FoldState::default();
        if !heavy {
            let _ = FoldRegionsUpdated::from((&mut folds, &core.buffer.rope));
        }
        core.viewport.fold_view =
            FoldView::from((&folds, LineCount::from(&core.buffer.rope).0 as u32));
        let editor_keymap: EditorKeymap = keymap.keymap();
        commands
            .entity(view)
            .insert((
                EditorBundle::new(core, highlight, folds),
                editor_keymap,
                vmux_git::GitDiffSource {
                    content: text.0.text.clone(),
                    dirty: false,
                },
            ))
            .remove::<(FileLoadTask, MissingFileView)>();
        if ParsedNote::supports(path) {
            commands
                .entity(view)
                .remove::<NoteSent>()
                .insert(vmux_ecs::Dirty::<OutlineRows>::new());
        }
        commands.entity(op).despawn();
    }
}

fn failed(
    mut failures: PopulatedMessageReader<Failed>,
    operations: Query<LoadOperationRow, With<Load>>,
    views: Query<LoadViewRow>,
    mut commands: Commands,
) {
    for Failed(op, reason, message, missing) in failures.read() {
        let Some((view, _, _)) = ActiveLoad::from((*op, &operations, &views)).0 else {
            continue;
        };
        commands
            .entity(view)
            .insert(FileBuffer::failed(*reason, message.clone()))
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
