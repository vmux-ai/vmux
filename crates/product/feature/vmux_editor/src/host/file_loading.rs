use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::QueryData;
use bevy_ecs::system::SystemParam;
use vmux_ecs::event::FileEncoding;
use vmux_ecs::{JobWake, OperationBundle, OperationState, OperationTarget};
use vmux_job::{BlockingTaskFailed, BlockingTaskRunning, JobSet};

use super::edit::highlight_cache::HighlightCache;
use super::editor::{Editor, FileView};
use super::explorer::OutlineDirty;
use super::file_jobs::{
    Bytes, BytesOutcome, Directory, DirectoryOutcome, FileJobsPlugin, Inspect, InspectOutcome,
};
use super::file_lifecycle::{
    EditorFileLoadedSet, FileBuffer, FileChangesSet, FileDir, ForcedEncoding, LoadFailure,
    MissingFileView,
};
use super::highlight::{HighlightScheme, Highlighter};
use super::keymap::{EditorKeymap, KeymapConfig};
use super::markdown::ParsedNote;
use super::media::FileMedia;
use super::note::NoteSent;
use super::parked_edits::Buffers;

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
struct Text(crate::encoding::DecodedText);

#[derive(Message)]
struct Failed {
    operation: Entity,
    reason: LoadFailure,
    message: String,
    missing: bool,
}

#[derive(SystemParam)]
struct Loads<'w, 's> {
    operations: Query<
        'w,
        's,
        (
            &'static Source,
            &'static OperationTarget,
            Option<&'static Encoding>,
            &'static OperationState,
        ),
        With<Load>,
    >,
    views: Query<'w, 's, (&'static FileView, &'static FileLoadTask)>,
}

impl Loads<'_, '_> {
    fn current(&self, operation: Entity) -> Option<(Entity, &Path, Option<FileEncoding>)> {
        let (source, target, encoding, state) = self.operations.get(operation).ok()?;
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            return None;
        }
        let (view, pending) = self.views.get(target.entity()).ok()?;
        if pending.operation != operation || view.path != source.0 {
            return None;
        }
        Some((
            target.entity(),
            &source.0,
            encoding.map(|encoding| encoding.0),
        ))
    }
}

fn accept(
    files: Query<
        (Entity, &FileView, Option<&ForcedEncoding>),
        (
            Without<FileBuffer>,
            Without<FileDir>,
            Without<FileMedia>,
            Without<Editor>,
            Without<FileLoadTask>,
        ),
    >,
    settings: Option<Res<crate::EditorSettings>>,
    mut buffers: Buffers,
    mut commands: Commands,
) {
    let keymap = KeymapConfig::resolve(settings.as_deref());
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
                    .insert(OutlineDirty);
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
    operations: Query<(Entity, &OperationState, Option<&OperationTarget>), With<Load>>,
    running: Query<
        &ChildOf,
        Or<(
            With<BlockingTaskRunning<InspectOutcome>>,
            With<BlockingTaskRunning<DirectoryOutcome>>,
            With<BlockingTaskRunning<BytesOutcome>>,
        )>,
    >,
    loads: Loads,
    mut commands: Commands,
) {
    for (operation, state, target) in &operations {
        if loads.current(operation).is_some() {
            continue;
        }
        if let Some(target) = target
            && let Ok((view, pending)) = loads.views.get(target.entity())
            && pending.operation == operation
        {
            if !matches!(state, OperationState::Pending | OperationState::Running)
                && loads
                    .operations
                    .get(operation)
                    .is_ok_and(|(source, _, _, _)| source.0 == view.path)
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
    jobs: Query<OutcomeRow<InspectOutcome>, OutcomeFilter<InspectOutcome>>,
    loads: Loads,
    mut commands: Commands,
) {
    for row in &jobs {
        let operation = row.parent.parent();
        commands.entity(row.job).despawn();
        if loads.current(operation).is_none() {
            continue;
        }
        let metadata = match (row.outcome, row.failed) {
            (Some(outcome), _) => outcome.0.as_ref().cloned().map_err(|e| e.to_string()),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        commands.entity(operation).insert(Metadata(metadata));
        if matches!(row.outcome, Some(InspectOutcome(Err(e))) if e.kind() == std::io::ErrorKind::NotFound)
        {
            commands.entity(operation).insert(Missing);
        }
    }
}

fn classify(
    inspected: Query<(Entity, &Metadata), Without<ReadText>>,
    loads: Loads,
    wake: Option<Res<JobWake>>,
    mut commands: Commands,
) {
    for (operation, metadata) in &inspected {
        let Some((view, path, _)) = loads.current(operation) else {
            continue;
        };
        if metadata.0.as_ref().is_ok_and(|metadata| metadata.is_dir()) {
            commands.spawn((
                OperationBundle::try_new("editor.file.directory").unwrap(),
                Name::new("Read editor directory"),
                ChildOf(operation),
                Directory {
                    path: path.to_path_buf(),
                },
            ));
            commands.entity(operation).remove::<Metadata>();
            if let Some(wake) = &wake {
                let _ = catch_unwind(AssertUnwindSafe(|| wake.0.wake_by_ref()));
            }
        } else if metadata.0.as_ref().is_ok_and(|metadata| metadata.is_file())
            && let Some(kind) = vmux_api::media::MediaKind::from_path(&path.to_string_lossy())
        {
            let mime = vmux_api::media::MediaKind::mime(&path.to_string_lossy())
                .unwrap_or("application/octet-stream")
                .to_string();
            commands
                .entity(view)
                .insert(FileMedia { kind, mime })
                .remove::<(FileLoadTask, MissingFileView)>();
            commands.entity(operation).despawn();
            continue;
        } else {
            commands.entity(operation).insert(ReadText);
        }
    }
}

fn prepare(
    inspected: Query<(Entity, &Metadata, Has<Missing>), With<ReadText>>,
    loads: Loads,
    wake: Option<Res<JobWake>>,
    mut failures: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for (operation, metadata, missing) in &inspected {
        let Some((_, path, _)) = loads.current(operation) else {
            continue;
        };
        commands.entity(operation).remove::<(Metadata, ReadText)>();
        let size = match &metadata.0 {
            Ok(metadata) if !metadata.is_file() => {
                failures.write(Failed {
                    operation,
                    reason: LoadFailure::Fatal,
                    message: format!("cannot open {}: not a regular file", path.display()),
                    missing: false,
                });
                continue;
            }
            Ok(metadata) => metadata.len(),
            Err(error) => {
                failures.write(Failed {
                    operation,
                    reason: LoadFailure::Fatal,
                    message: format!("cannot open {}: {error}", path.display()),
                    missing,
                });
                continue;
            }
        };
        if size > Highlighter::MAX_VIEW_BYTES {
            failures.write(Failed {
                operation,
                reason: LoadFailure::Fatal,
                message: format!(
                    "file too large ({size} bytes, max {})",
                    Highlighter::MAX_VIEW_BYTES
                ),
                missing: false,
            });
            continue;
        }
        if size > Highlighter::MAX_HIGHLIGHT_BYTES {
            commands.entity(operation).insert(Heavy);
        }
        commands.spawn((
            OperationBundle::try_new("editor.file.bytes").unwrap(),
            Name::new("Read editor file bytes"),
            ChildOf(operation),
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
    jobs: Query<OutcomeRow<DirectoryOutcome>, OutcomeFilter<DirectoryOutcome>>,
    loads: Loads,
    mut failures: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for row in &jobs {
        let operation = row.parent.parent();
        commands.entity(row.job).despawn();
        let Some((view, _, _)) = loads.current(operation) else {
            continue;
        };
        let mut entries = match (row.outcome, row.failed) {
            (Some(DirectoryOutcome(Ok(entries))), _) => entries.clone(),
            (Some(DirectoryOutcome(Err(_))), _) => Vec::new(),
            (None, Some(failed)) => {
                failures.write(Failed {
                    operation,
                    reason: LoadFailure::Fatal,
                    message: failed.error.to_string(),
                    missing: false,
                });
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
        commands.entity(operation).despawn();
    }
}

fn read(
    jobs: Query<OutcomeRow<BytesOutcome>, OutcomeFilter<BytesOutcome>>,
    loads: Loads,
    mut failures: MessageWriter<Failed>,
    mut commands: Commands,
) {
    for row in &jobs {
        let operation = row.parent.parent();
        commands.entity(row.job).despawn();
        let Some((_, path, encoding)) = loads.current(operation) else {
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
                let missing = matches!(row.outcome, Some(BytesOutcome(Err(error))) if error.kind() == std::io::ErrorKind::NotFound);
                failures.write(Failed {
                    operation,
                    reason: LoadFailure::Fatal,
                    message: format!("cannot read {}: {error}", path.display()),
                    missing,
                });
                continue;
            }
        };
        let decoded = match encoding {
            Some(encoding) => crate::encoding::DecodedText::forced(bytes, encoding),
            None => match crate::encoding::DecodedText::try_from(bytes.as_slice()) {
                Ok(decoded) => decoded,
                Err(()) => {
                    failures.write(Failed {
                        operation,
                        reason: LoadFailure::Undecodable,
                        message: format!("not a text file: {}", path.display()),
                        missing: false,
                    });
                    continue;
                }
            },
        };
        commands.entity(operation).insert(Text(decoded));
    }
}

fn loaded(
    texts: Query<(Entity, &Text, Has<Heavy>)>,
    loads: Loads,
    settings: Option<Res<crate::EditorSettings>>,
    scheme: Option<Res<HighlightScheme>>,
    mut revisions: Query<&mut super::editor::FileDocumentRevision>,
    mut commands: Commands,
) {
    let keymap = KeymapConfig::resolve(settings.as_deref());
    let dark = scheme.as_deref().is_none_or(|scheme| scheme.dark);
    for (operation, text, heavy) in &texts {
        let Some((view, path, _)) = loads.current(operation) else {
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
            let _ = crate::host::fold::FoldRegionsUpdated::from((&mut folds, &core.buffer.rope));
        }
        core.viewport.fold_view =
            crate::host::fold::FoldView::from((&folds, core.buffer.rope.len_lines().max(1) as u32));
        let editor_keymap: EditorKeymap = keymap.keymap();
        commands
            .entity(view)
            .insert((
                crate::host::editor::EditorBundle::new(core, highlight, folds),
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
                .insert(OutlineDirty);
        }
        commands.entity(operation).despawn();
    }
}

fn failed(mut failures: MessageReader<Failed>, loads: Loads, mut commands: Commands) {
    for failure in failures.read() {
        let Some((view, _, _)) = loads.current(failure.operation) else {
            continue;
        };
        commands
            .entity(view)
            .insert(FileBuffer::failed(failure.reason, failure.message.clone()))
            .remove::<FileLoadTask>();
        if failure.missing {
            commands.entity(view).insert(MissingFileView);
        } else {
            commands.entity(view).remove::<MissingFileView>();
        }
        commands.entity(failure.operation).despawn();
    }
}

#[cfg(test)]
mod tests;
