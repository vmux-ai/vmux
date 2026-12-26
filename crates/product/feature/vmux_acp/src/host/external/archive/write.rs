use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::session::provider::{ArchiveWrite, ArchiveWritten, Source};
use vmux_contract::session::{
    ArchiveState, ProviderArchiveCompleted, ProviderArchiveWriteRequest, ProviderKind,
    ProviderSessionId,
};
use vmux_ecs::EntityTarget;
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_job::{BlockingSubmit, BlockingTaskFailed, BlockingTaskPlugin, Lane};

use super::{ContextReads, RefreshRequested, StorageReads};
use crate::host::external::{ExternalPhase, SourceKind, codex};

pub(super) struct ArchiveRetryDeadline;

pub(super) struct WritePlugin;

impl Plugin for WritePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<ArchiveRetryDeadline>::default(),
            BlockingTaskPlugin::<ArchiveWriteOutcome>::default(),
        ))
        .add_observer(cancel)
        .add_systems(
            Update,
            (retire_contexts, finish, write)
                .chain()
                .in_set(ExternalPhase::ArchiveWrite),
        );
    }
}

#[derive(Component)]
pub(super) struct ArchiveWriteOutcome(
    pub(super) Option<Result<ArchiveState, codex::ArchiveFailure>>,
);

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct WriteInFlight;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct Retired;

#[derive(Component)]
#[component(storage = "SparseSet")]
struct NativeDrained;

#[derive(Component, Default)]
pub(super) struct WriteAttempt {
    pub(super) count: u8,
}

#[derive(bevy_ecs::query::QueryData)]
struct QueuedWrite {
    entity: Entity,
    parent: &'static EntityTarget<Source>,
    request: &'static ArchiveWrite,
    kind: &'static ProviderKind,
    id: &'static ProviderSessionId,
    state: &'static vmux_ecs::OperationState,
    root: &'static vmux_ecs::Cwd,
    attempt: &'static WriteAttempt,
}

fn write(
    storage: StorageReads,
    mut requests: MessageReader<ProviderArchiveWriteRequest>,
    tasks: Query<(), With<WriteInFlight>>,
    queued: Query<
        QueuedWrite,
        (
            Without<WriteInFlight>,
            Without<Retired>,
            Without<Deadline<ArchiveRetryDeadline>>,
        ),
    >,
    mut completed: MessageWriter<ProviderArchiveCompleted>,
    mut commands: Commands,
    mut submit: BlockingSubmit,
) {
    let paths = storage.paths();
    let mut source = storage.source(SourceKind::Codex);
    let mut running = !tasks.is_empty();
    if !running {
        let mut next = None;
        for item in &queued {
            if *item.state != vmux_ecs::OperationState::Pending
                || storage
                    .sources
                    .get(vmux_ecs::EntityTargetOps(*item.parent).entity())
                    .is_err()
            {
                continue;
            }
            let priority = (item.request.revision, item.entity);
            if next.is_none_or(|previous| priority < previous) {
                next = Some(priority);
            }
        }
        if let Some((_, entity)) = next {
            let item = queued.get(entity).expect("queued archive operation");
            let root = item.root.0.clone();
            let sid = item.id.0.clone();
            let archived = item.request.archived;
            if submit.spawn(entity, Lane::Short, move || {
                ArchiveWriteOutcome(Some(codex::Reader::at(&root).set_archive(&sid, archived)))
            }) {
                commands.entity(entity).insert((
                    vmux_ecs::OperationState::Running,
                    WriteInFlight,
                    WriteAttempt {
                        count: item.attempt.count + 1,
                    },
                ));
                running = true;
            }
        }
    }
    for request in requests.read() {
        let Some(paths) = paths.as_ref().filter(|_| request.kind.0 == "acp:codex") else {
            completed.write(ProviderArchiveCompleted {
                kind: request.kind.clone(),
                id: request.id.clone(),
                archived: request.archived,
                revision: request.revision,
                success: false,
            });
            continue;
        };
        let source_entity = match source {
            Some(source) => source,
            None => {
                let entity = commands.spawn(SourceKind::Codex.bundle()).id();
                source = Some(entity);
                entity
            }
        };
        let operation = commands
            .spawn((
                ArchiveWrite {
                    archived: request.archived,
                    revision: request.revision,
                },
                request.kind.clone(),
                request.id.clone(),
                EntityTarget::<Source>::new(source_entity),
                vmux_ecs::Cwd(paths.codex.clone()),
                WriteAttempt::default(),
                vmux_ecs::OperationRetained,
                storage.context(),
                vmux_ecs::OperationBundle::try_new("provider archive")
                    .expect("archive operation kind"),
            ))
            .id();
        if !running {
            let root = paths.codex.clone();
            let sid = request.id.0.clone();
            let archived = request.archived;
            if submit.spawn(operation, Lane::Short, move || {
                ArchiveWriteOutcome(Some(codex::Reader::at(&root).set_archive(&sid, archived)))
            }) {
                commands.entity(operation).insert((
                    vmux_ecs::OperationState::Running,
                    WriteInFlight,
                    WriteAttempt { count: 1 },
                ));
                running = true;
            }
        }
    }
}

fn cancel(
    event: On<Remove<Source>>,
    requests: Query<(
        Entity,
        &EntityTarget<Source>,
        &ArchiveWrite,
        &ProviderKind,
        &ProviderSessionId,
        &vmux_ecs::OperationState,
        Has<WriteInFlight>,
        Has<Deadline<ArchiveRetryDeadline>>,
        Has<NativeDrained>,
    )>,
    mut completed: MessageWriter<ProviderArchiveCompleted>,
    mut commands: Commands,
) {
    for (entity, source, request, kind, id, state, running, retry, drained) in &requests {
        if vmux_ecs::EntityTargetOps(*source).entity() != event.entity
            || !matches!(
                state,
                vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
            )
        {
            continue;
        }
        commands.entity(entity).try_insert(Retired);
        if running || retry {
            continue;
        }
        if drained {
            commands
                .entity(entity)
                .try_insert(vmux_ecs::OperationState::Canceled)
                .try_remove::<vmux_ecs::OperationRetained>();
            continue;
        }
        completed.write(ProviderArchiveCompleted {
            kind: kind.clone(),
            id: id.clone(),
            archived: request.archived,
            revision: request.revision,
            success: false,
        });
        commands
            .entity(entity)
            .try_insert(vmux_ecs::OperationState::Canceled)
            .try_remove::<vmux_ecs::OperationRetained>();
    }
}

fn retire_contexts(
    operations: Query<(
        Entity,
        &EntityTarget<Source>,
        &ArchiveWrite,
        &ProviderKind,
        &ProviderSessionId,
        &vmux_ecs::OperationState,
        Option<&vmux_contract::session::provider::NativeContext>,
        Has<WriteInFlight>,
        Has<Deadline<ArchiveRetryDeadline>>,
        Has<NativeDrained>,
    )>,
    sources: Query<(), With<Source>>,
    profiles: Query<vmux_ecs::profile::ActiveProfileQuery>,
    mut completed: MessageWriter<ProviderArchiveCompleted>,
    mut commands: Commands,
) {
    let current = profiles.single().ok();
    for (entity, source, request, kind, id, state, context, running, retry, drained) in &operations
    {
        if !matches!(
            state,
            vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
        ) {
            continue;
        }
        if sources.contains(vmux_ecs::EntityTargetOps(*source).entity())
            && context.is_none_or(|context| {
                *context
                    == vmux_contract::session::provider::NativeContext::capture(
                        current.as_ref().map(|profile| profile.entity),
                        current.as_ref().map(|profile| &profile.profile.0),
                        current.as_ref().map(|profile| &profile.directories.0),
                    )
            })
        {
            continue;
        }
        commands.entity(entity).insert(Retired);
        if running || retry {
            continue;
        }
        if !drained {
            completed.write(ProviderArchiveCompleted {
                kind: kind.clone(),
                id: id.clone(),
                archived: request.archived,
                revision: request.revision,
                success: false,
            });
        }
        commands
            .entity(entity)
            .insert(vmux_ecs::OperationState::Canceled)
            .remove::<vmux_ecs::OperationRetained>();
    }
}

#[derive(bevy_ecs::query::QueryData)]
#[query_data(mutable)]
struct CompletedWrite {
    operation: Entity,
    parent: &'static EntityTarget<Source>,
    request: &'static ArchiveWrite,
    kind: &'static ProviderKind,
    id: &'static ProviderSessionId,
    outcome: Option<&'static mut ArchiveWriteOutcome>,
    failed: Option<&'static BlockingTaskFailed<ArchiveWriteOutcome>>,
    attempt: &'static WriteAttempt,
    retired: Has<Retired>,
}

fn finish(
    mut tasks: Populated<
        CompletedWrite,
        Or<(
            With<ArchiveWriteOutcome>,
            With<BlockingTaskFailed<ArchiveWriteOutcome>>,
        )>,
    >,
    clock: Option<Res<Clock>>,
    current: ContextReads,
    mut observations: MessageWriter<ArchiveWritten>,
    mut completed: MessageWriter<ProviderArchiveCompleted>,
    mut commands: Commands,
) {
    for mut item in &mut tasks {
        let operation = item.operation;
        let result = match (item.outcome.as_deref_mut(), item.failed) {
            (Some(outcome), _) => outcome.0.take().unwrap_or_else(|| {
                Err(codex::ArchiveFailure {
                    message: "archive write result consumed".into(),
                    retryable: false,
                })
            }),
            (None, Some(failed)) => Err(codex::ArchiveFailure {
                message: failed.error.to_string(),
                retryable: false,
            }),
            (None, None) => continue,
        };
        commands.entity(operation).remove::<(
            WriteInFlight,
            ArchiveWriteOutcome,
            BlockingTaskFailed<ArchiveWriteOutcome>,
        )>();
        let current = !item.retired
            && current.matches(operation, vmux_ecs::EntityTargetOps(*item.parent).entity());
        if current
            && let Err(error) = &result
            && error.retryable
            && item.attempt.count < 3
        {
            let delay =
                std::time::Duration::from_millis(40 << (item.attempt.count.saturating_sub(1)));
            let mut target = commands.entity(operation);
            target.insert((
                vmux_ecs::OperationState::Pending,
                WriteAttempt {
                    count: item.attempt.count,
                },
            ));
            if let Some(clock) = clock.as_deref() {
                target.insert(Deadline::<ArchiveRetryDeadline>::after(clock, delay));
            }
            continue;
        }
        let success = current && result.is_ok();
        if !current {
            commands
                .entity(operation)
                .insert(vmux_ecs::OperationState::Canceled);
        } else {
            match result {
                Ok(state) => {
                    observations.write(ArchiveWritten { operation, state });
                    commands
                        .entity(vmux_ecs::EntityTargetOps(*item.parent).entity())
                        .insert(RefreshRequested);
                }
                Err(error) => {
                    tracing::warn!("failed to archive Codex session: {}", error.message);
                    commands
                        .entity(operation)
                        .insert(vmux_ecs::OperationState::Failed);
                    if let Ok(error) = vmux_ecs::OperationError::new(error.message) {
                        commands.entity(operation).insert(error);
                    }
                }
            }
        }
        commands.entity(operation).insert(NativeDrained);
        completed.write(ProviderArchiveCompleted {
            kind: item.kind.clone(),
            id: item.id.clone(),
            archived: item.request.archived,
            revision: item.request.revision,
            success,
        });
        if !success {
            commands
                .entity(operation)
                .remove::<vmux_ecs::OperationRetained>();
        }
    }
}
