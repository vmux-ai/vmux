use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tracing::warn;
use vmux_ecs::{Active, BaseRevision, Cwd, EntityTarget, Operation, OperationState, Revision};
use vmux_job::{JobOwner, JobOwnership, JobPlugin, JobRequest, JobResult, JobSet};

use super::codec::{Codec, Content};
use super::jobs::{FileJob, ScopeJob};
use super::{File, Loaded, Reconcile, Records, Saved, ScopeRequest, Scoped};

pub(crate) struct ApprovalSyncPlugin;

impl bevy_app::Plugin for ApprovalSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            JobPlugin::<FileJob>::default(),
            JobPlugin::<ScopeJob>::default(),
        ))
        .configure_sets(
            Update,
            crate::approval::Prepare.after(vmux_ecs::service::ServiceMessageSet),
        )
        .add_systems(
            Update,
            (read, scope)
                .after(crate::approval::Prepare)
                .before(JobSet::Submit),
        )
        .add_systems(
            Update,
            (finish, finish_scope)
                .after(JobSet::Apply)
                .before(crate::approval::Resolve),
        )
        .add_systems(PostUpdate, write)
        .add_message::<AppExit>()
        .add_systems(Last, flush);
    }
}

fn read(mut files: Query<(Entity, &mut File)>, mut commands: Commands) {
    for (file, mut state) in &mut files {
        if state.loaded || state.read_failed || state.read.is_some() || state.write.is_some() {
            continue;
        }
        let Some(path) = state.path.clone() else {
            continue;
        };
        let operation = commands
            .spawn((
                Operation::bundle("approval.read").unwrap(),
                JobRequest(FileJob::read(path)),
                EntityTarget::<File>::new(file),
                BaseRevision(0),
            ))
            .id();
        state.read = Some(operation);
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
struct ScopeDispatched;

fn scope(
    requests: Query<
        (Entity, &Cwd, &OperationState),
        (With<ScopeRequest>, Without<ScopeDispatched>),
    >,
    mut commands: Commands,
) {
    for (entity, cwd, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        commands
            .entity(entity)
            .insert((JobRequest(ScopeJob(cwd.0.clone())), ScopeDispatched));
    }
}

fn write(
    grants: Records,
    requests: Query<&ScopeRequest>,
    mut files: Query<(Entity, &mut File, &Revision, &BaseRevision)>,
    mut commands: Commands,
) {
    for (file, mut state, revision, saved) in &mut files {
        if !state.loaded
            || state.write_failed
            || state.read.is_some()
            || state.write.is_some()
            || revision.0 == saved.0
        {
            continue;
        }
        if requests
            .iter()
            .any(|request| request.file == file && request.consent)
        {
            continue;
        }
        let Some(path) = state.path.clone() else {
            continue;
        };
        let bytes = match Vec::try_from(Codec::from(grants.records(file))) {
            Ok(bytes) => bytes,
            Err(error) => {
                state.write_failed = true;
                warn!("approval encoding failed: {error}");
                continue;
            }
        };
        let operation = commands
            .spawn((
                Operation::bundle("approval.write").unwrap(),
                JobRequest(FileJob::write(path, bytes, state.fingerprint)),
                EntityTarget::<File>::new(file),
                BaseRevision(revision.0),
            ))
            .id();
        state.write = Some(operation);
    }
}

fn finish(
    mut results: Query<(
        Entity,
        &EntityTarget<File>,
        &BaseRevision,
        &mut JobResult<FileJob>,
        &JobOwner<FileJob>,
        Option<&ChildOf>,
    )>,
    mut loaded: MessageWriter<Loaded>,
    mut saved: MessageWriter<Saved>,
    files: Query<&File>,
    mut commands: Commands,
) {
    for (operation, target, revision, mut result, owner, parent) in &mut results {
        if !owner.accepts(parent) {
            continue;
        }
        let Ok(file) = files.get(vmux_ecs::EntityTargetOps(*target).entity()) else {
            commands.entity(operation).despawn();
            continue;
        };
        let is_read = file.read == Some(operation);
        let is_write = file.write == Some(operation);
        if !is_read && !is_write {
            continue;
        }
        let output = std::mem::replace(&mut result.0, Err("approval result consumed".into()));
        match output {
            Ok(Ok(Content::Read {
                records,
                fingerprint,
            })) if is_read => {
                loaded.write(Loaded {
                    file: vmux_ecs::EntityTargetOps(*target).entity(),
                    operation,
                    fingerprint,
                    result: Ok(records),
                });
            }
            Ok(Ok(Content::Written(fingerprint))) if is_write => {
                saved.write(Saved {
                    file: vmux_ecs::EntityTargetOps(*target).entity(),
                    operation,
                    revision: revision.0,
                    fingerprint: Some(fingerprint),
                    result: Ok(()),
                });
            }
            Ok(Err(error)) | Err(error) => {
                warn!("approval file IO failed: {error}");
                if is_read {
                    loaded.write(Loaded {
                        file: vmux_ecs::EntityTargetOps(*target).entity(),
                        operation,
                        fingerprint: None,
                        result: Err(error),
                    });
                } else {
                    saved.write(Saved {
                        file: vmux_ecs::EntityTargetOps(*target).entity(),
                        operation,
                        revision: revision.0,
                        fingerprint: None,
                        result: Err(error),
                    });
                }
            }
            _ => {}
        }
        commands.entity(operation).remove::<JobResult<FileJob>>();
    }
}

fn finish_scope(
    mut results: Query<(Entity, &mut JobResult<ScopeJob>), With<ScopeRequest>>,
    mut scoped: MessageWriter<Scoped>,
    mut commands: Commands,
) {
    for (operation, mut result) in &mut results {
        let result = std::mem::replace(&mut result.0, Err("approval scope result consumed".into()));
        match result {
            Ok(Ok((repository, directory))) => {
                scoped.write(Scoped {
                    operation,
                    repository,
                    directory,
                });
            }
            Ok(Err(error)) | Err(error) => {
                warn!("approval scope IO failed: {error}");
                let op_error = vmux_ecs::OperationError::new(error).unwrap_or_else(|_| {
                    vmux_ecs::OperationError::new("approval scope IO failed").unwrap()
                });
                commands
                    .entity(operation)
                    .remove::<(ScopeRequest, ScopeDispatched)>()
                    .insert((OperationState::Failed, op_error));
            }
        }
        commands.entity(operation).remove::<JobResult<ScopeJob>>();
    }
}

fn flush(world: &mut World) {
    if world.resource::<Messages<AppExit>>().is_empty() {
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(4);
    world.run_schedule(Reconcile);
    let requests: Vec<_> = world
        .query::<(Entity, &ScopeRequest, &Cwd)>()
        .iter(world)
        .filter(|(_, request, _)| request.consent)
        .map(|(entity, _, cwd)| (entity, cwd.0.clone()))
        .collect();
    for (operation, path) in requests {
        if Instant::now() >= deadline {
            break;
        }
        match ScopeJob(path).execute(&vmux_job::CancelToken::none()) {
            Ok((repository, directory)) => {
                world.write_message(Scoped {
                    operation,
                    repository,
                    directory,
                });
            }
            Err(error) => warn!("approval exit scope failed: {error}"),
        }
    }
    world.run_schedule(Reconcile);
    let mut files: Vec<_> = world
        .query::<(Entity, &File, Has<Active>)>()
        .iter(world)
        .filter_map(|(entity, file, active)| file.path.clone().map(|path| (entity, path, active)))
        .collect();
    files.sort_unstable_by_key(|(entity, _, active)| (!*active, *entity));
    for (file, path, _) in files {
        if Instant::now() >= deadline {
            warn!("approval exit finalization exceeded its lock budget");
            break;
        }
        FlushFile {
            file,
            path,
            deadline,
        }
        .apply(world);
    }
}

struct FlushFile {
    file: Entity,
    path: PathBuf,
    deadline: Instant,
}

impl Command for FlushFile {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Self {
            file,
            path,
            deadline,
        } = self;
        let dirty = world.get::<Revision>(file).map(|revision| revision.0)
            != world.get::<BaseRevision>(file).map(|saved| saved.0);
        if !dirty {
            return;
        }
        let pending = [
            world.get::<File>(file).and_then(|state| state.read),
            world.get::<File>(file).and_then(|state| state.write),
        ];
        for operation in pending.into_iter().flatten() {
            world.despawn(operation);
        }
        let state = world.get_mut::<File>(file).unwrap().into_inner();
        state.read = None;
        state.write = None;
        let read = FlushRead {
            file,
            path: path.clone(),
            deadline,
        }
        .apply(world);
        if read.is_err() {
            return;
        }
        let bytes = match world.run_system_once(move |grants: Records| {
            Vec::try_from(Codec::from(grants.records(file)))
        }) {
            Ok(Ok(bytes)) => bytes,
            Ok(Err(error)) => {
                warn!("approval exit encoding failed: {error}");
                return;
            }
            Err(error) => {
                warn!("approval exit snapshot failed: {error}");
                return;
            }
        };
        let fingerprint = world.get::<File>(file).unwrap().fingerprint;
        let revision = world.get::<Revision>(file).unwrap().0;
        let operation = world
            .spawn((
                Operation::bundle("approval.exit-write").unwrap().running(),
                EntityTarget::<File>::new(file),
                BaseRevision(revision),
            ))
            .id();
        world.get_mut::<File>(file).unwrap().write = Some(operation);
        match FileJob::write(path, bytes, fingerprint)
            .execute(deadline, &vmux_job::CancelToken::none())
        {
            Ok(Content::Written(fingerprint)) => {
                world.write_message(Saved {
                    file,
                    operation,
                    revision,
                    fingerprint: Some(fingerprint),
                    result: Ok(()),
                });
                world.run_schedule(Reconcile);
                world
                    .entity_mut(operation)
                    .insert(OperationState::Succeeded);
            }
            Err(error) => {
                world.write_message(Saved {
                    file,
                    operation,
                    revision,
                    fingerprint: None,
                    result: Err(error.clone()),
                });
                world.run_schedule(Reconcile);
                world.entity_mut(operation).insert(OperationState::Failed);
                warn!("approval exit write failed: {error}");
            }
            _ => {}
        }
    }
}

struct FlushRead {
    file: Entity,
    path: PathBuf,
    deadline: Instant,
}

impl Command for FlushRead {
    type Out = Result<(), std::io::Error>;

    fn apply(self, world: &mut World) -> Result<(), std::io::Error> {
        let Self {
            file,
            path,
            deadline,
        } = self;
        let operation = world
            .spawn((
                Operation::bundle("approval.exit-read").unwrap().running(),
                EntityTarget::<File>::new(file),
            ))
            .id();
        world.get_mut::<File>(file).unwrap().read = Some(operation);
        match FileJob::read(path).execute(deadline, &vmux_job::CancelToken::none()) {
            Ok(Content::Read {
                records,
                fingerprint,
            }) => {
                world.write_message(Loaded {
                    file,
                    operation,
                    fingerprint,
                    result: Ok(records),
                });
                world.run_schedule(Reconcile);
                world.despawn(operation);
                Ok(())
            }
            Err(error) => {
                world.write_message(Loaded {
                    file,
                    operation,
                    fingerprint: None,
                    result: Err(error.clone()),
                });
                world.run_schedule(Reconcile);
                warn!("approval exit read failed: {error}");
                Err(std::io::Error::other(error))
            }
            _ => Err(std::io::Error::other("unexpected approval read content")),
        }
    }
}
