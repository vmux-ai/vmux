use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tracing::warn;
use vmux_contract::session::AgentId;
use vmux_ecs::{
    Active, BaseRevision, Cwd, EntityTarget, Operation, OperationBundle, OperationState, Revision,
};
use vmux_job::{BlockingTaskFailed, JobSet};

use super::codec::{Codec, Content};
use super::jobs::{
    ApprovalJobsPlugin, FileIoOutcome, FileJob, FlushRead, PendingFileIo, PendingScopeResolve,
    ResolvedScope, ScopeJob, ScopeResolveOutcome,
};
use super::{Agent, File, Grant, Loaded, PendingScope, Reconcile, Saved, Scope, Scoped};

pub(crate) struct ApprovalSyncPlugin;

impl bevy_app::Plugin for ApprovalSyncPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(ApprovalJobsPlugin)
            .configure_sets(
                Update,
                crate::approval::Prepare.after(vmux_transport::ServiceMessageSet),
            )
            .add_systems(
                Update,
                (cancel_reparented, read, scope)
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

#[derive(Component, Clone, Copy)]
struct ExpectedOwner(Option<Entity>);

fn cancel_reparented(
    mut operations: Populated<
        (Option<&ChildOf>, &ExpectedOwner, &mut OperationState),
        With<Operation>,
    >,
) {
    for (parent, expected, mut state) in &mut operations {
        if matches!(*state, OperationState::Pending | OperationState::Running)
            && parent.map(ChildOf::parent) != expected.0
        {
            *state = OperationState::Canceled;
        }
    }
}

fn read(mut files: Populated<(Entity, &mut File)>, mut commands: Commands) {
    for (file, mut state) in &mut files {
        if state.loaded || state.read_failed || state.read.is_some() || state.write.is_some() {
            continue;
        }
        let Some(path) = state.path.clone() else {
            continue;
        };
        let operation = commands
            .spawn((
                OperationBundle::try_new("approval.read").unwrap(),
                PendingFileIo(FileJob::read(path)),
                ExpectedOwner(None),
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
    requests: Populated<
        (Entity, &Cwd, &OperationState),
        (With<PendingScope>, Without<ScopeDispatched>),
    >,
    mut commands: Commands,
) {
    for (entity, cwd, state) in &requests {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        commands
            .entity(entity)
            .insert((PendingScopeResolve(cwd.0.clone()), ScopeDispatched));
    }
}

fn write(
    agents: Query<(&ChildOf, &AgentId), With<Agent>>,
    scopes: Query<(&ChildOf, &Scope, &Name)>,
    rules: Query<(&ChildOf, &Name), With<Grant>>,
    requests: Query<&PendingScope>,
    mut files: Query<(Entity, &mut File, &Revision, &BaseRevision)>,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    let mut queued = false;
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
        let mut records = Vec::new();
        for (parent, name) in &rules {
            let Ok((parent, scope, directory)) = scopes.get(parent.parent()) else {
                continue;
            };
            if scope.session.is_some() {
                continue;
            }
            let Ok((parent, agent)) = agents.get(parent.parent()) else {
                continue;
            };
            if parent.parent() == file {
                records.push((agent.0.as_str(), directory.as_str(), name.as_str()));
            }
        }
        let bytes = match Vec::try_from(Codec::from(records)) {
            Ok(bytes) => bytes,
            Err(error) => {
                state.write_failed = true;
                warn!("approval encoding failed: {error}");
                continue;
            }
        };
        let operation = commands
            .spawn((
                OperationBundle::try_new("approval.write").unwrap(),
                PendingFileIo(FileJob::write(path, bytes, state.fingerprint)),
                ExpectedOwner(None),
                EntityTarget::<File>::new(file),
                BaseRevision(revision.0),
            ))
            .id();
        state.write = Some(operation);
        queued = true;
    }
    if queued && let Some(wake) = wake {
        wake.0.wake_by_ref();
    }
}

fn finish(
    mut results: Populated<
        (
            Entity,
            &EntityTarget<File>,
            &BaseRevision,
            Option<&mut FileIoOutcome>,
            Option<&BlockingTaskFailed<FileIoOutcome>>,
            &ExpectedOwner,
            Option<&ChildOf>,
        ),
        Or<(With<FileIoOutcome>, With<BlockingTaskFailed<FileIoOutcome>>)>,
    >,
    mut loaded: MessageWriter<Loaded>,
    mut saved: MessageWriter<Saved>,
    files: Query<&File>,
    mut commands: Commands,
) {
    for (operation, target, revision, outcome, failed, owner, parent) in &mut results {
        if parent.map(ChildOf::parent) != owner.0 {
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
        let output = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("approval result consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        match output {
            Ok(Content::Read {
                records,
                fingerprint,
            }) if is_read => {
                loaded.write(Loaded {
                    file: vmux_ecs::EntityTargetOps(*target).entity(),
                    operation,
                    fingerprint,
                    result: Ok(records),
                });
            }
            Ok(Content::Written(fingerprint)) if is_write => {
                saved.write(Saved {
                    file: vmux_ecs::EntityTargetOps(*target).entity(),
                    operation,
                    revision: revision.0,
                    fingerprint: Some(fingerprint),
                    result: Ok(()),
                });
            }
            Err(error) => {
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
        commands
            .entity(operation)
            .remove::<(FileIoOutcome, BlockingTaskFailed<FileIoOutcome>)>();
    }
}

fn finish_scope(
    mut results: Populated<
        (
            Entity,
            Option<&mut ScopeResolveOutcome>,
            Option<&BlockingTaskFailed<ScopeResolveOutcome>>,
        ),
        (
            With<PendingScope>,
            Or<(
                With<ScopeResolveOutcome>,
                With<BlockingTaskFailed<ScopeResolveOutcome>>,
            )>,
        ),
    >,
    mut scoped: MessageWriter<Scoped>,
    mut commands: Commands,
) {
    for (operation, outcome, failed) in &mut results {
        let result = match (outcome, failed) {
            (Some(mut outcome), _) => outcome
                .0
                .take()
                .unwrap_or_else(|| Err("approval scope result consumed".into())),
            (None, Some(failed)) => Err(failed.error.to_string()),
            (None, None) => continue,
        };
        match result {
            Ok(ResolvedScope {
                repository,
                directory,
            }) => {
                scoped.write(Scoped {
                    operation,
                    repository,
                    directory,
                });
            }
            Err(error) => {
                warn!("approval scope IO failed: {error}");
                let op_error = vmux_ecs::OperationError::new(error).unwrap_or_else(|_| {
                    vmux_ecs::OperationError::new("approval scope IO failed").unwrap()
                });
                commands
                    .entity(operation)
                    .remove::<(PendingScope, ScopeDispatched)>()
                    .insert((OperationState::Failed, op_error));
            }
        }
        commands
            .entity(operation)
            .remove::<(ScopeResolveOutcome, BlockingTaskFailed<ScopeResolveOutcome>)>();
    }
}

fn flush(world: &mut World) {
    if world.resource::<Messages<AppExit>>().is_empty() {
        return;
    }
    let deadline = Instant::now() + Duration::from_secs(4);
    world.run_schedule(Reconcile);
    let requests: Vec<_> = world
        .query::<(Entity, &PendingScope, &Cwd)>()
        .iter(world)
        .filter(|(_, request, _)| request.consent)
        .map(|(entity, _, cwd)| (entity, cwd.0.clone()))
        .collect();
    for (operation, path) in requests {
        if Instant::now() >= deadline {
            break;
        }
        match ResolvedScope::try_from((&ScopeJob(path), &vmux_job::CancelToken::none())) {
            Ok(ResolvedScope {
                repository,
                directory,
            }) => {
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
        if world.get::<Revision>(file).map(|r| r.0) == world.get::<BaseRevision>(file).map(|s| s.0)
        {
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
        let bytes = match world.run_system_once(
            move |agents: Query<(&ChildOf, &AgentId), With<Agent>>,
                  scopes: Query<(&ChildOf, &Scope, &Name)>,
                  rules: Query<(&ChildOf, &Name), With<Grant>>| {
                let records: Vec<_> = rules
                    .iter()
                    .filter_map(|(parent, name)| {
                        let (parent, scope, directory) = scopes.get(parent.parent()).ok()?;
                        let (parent, agent) = scope
                            .session
                            .is_none()
                            .then(|| agents.get(parent.parent()).ok())??;
                        (parent.parent() == file).then_some((
                            agent.0.as_str(),
                            directory.as_str(),
                            name.as_str(),
                        ))
                    })
                    .collect();
                Vec::try_from(Codec::from(records))
            },
        ) {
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
                OperationBundle::try_new("approval.exit-write")
                    .unwrap()
                    .running(),
                EntityTarget::<File>::new(file),
                BaseRevision(revision),
            ))
            .id();
        world.get_mut::<File>(file).unwrap().write = Some(operation);
        let (fingerprint, result, state) = match Content::try_from((
            &FileJob::write(path, bytes, fingerprint),
            deadline,
            &vmux_job::CancelToken::none(),
        )) {
            Ok(Content::Written(fp)) => (Some(fp), Ok(()), OperationState::Succeeded),
            Err(error) => {
                warn!("approval exit write failed: {error}");
                (None, Err(error), OperationState::Failed)
            }
            _ => return,
        };
        world.write_message(Saved {
            file,
            operation,
            revision,
            fingerprint,
            result,
        });
        world.run_schedule(Reconcile);
        world.entity_mut(operation).insert(state);
    }
}
