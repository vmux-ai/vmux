use std::path::PathBuf;
use std::time::Instant;

use bevy::prelude::*;
use bevy::tasks::{IoTaskPool, Task, futures_lite::future};
use bevy::winit::{EventLoopProxyWrapper, WinitUserEvent};
use vmux_ecs::EntityTarget;
use vmux_session::provider::{ArchiveWrite, ArchiveWritten, Source};
use vmux_session::{
    ArchiveState, ProviderArchiveCompleted, ProviderArchiveWriteRequest, ProviderKind,
    ProviderSessionId,
};

use super::{ContextReads, RefreshRequested, StorageReads};
use crate::host::external::{ExternalPhase, SourceKind, codex};

pub(super) struct WritePlugin;

impl bevy::prelude::Plugin for WritePlugin {
    fn build(&self, app: &mut App) {
        app.add_observer(cancel).add_systems(
            Update,
            (drain_retry_wakes, retire_contexts, finish, write)
                .chain()
                .in_set(ExternalPhase::ArchiveWrite),
        );
    }
}

#[derive(Component)]
pub(super) struct WriteTask(pub(super) Task<Result<ArchiveState, codex::ArchiveFailure>>);

#[derive(Component)]
struct Retired;

#[derive(Component)]
struct NativeDrained;

#[derive(Component, Default)]
pub(super) struct WriteAttempt {
    pub(super) count: u8,
    pub(super) retry_at: Option<Instant>,
}

#[derive(Component)]
pub(super) struct RetryWake(Task<()>);

impl RetryWake {
    fn spawn(
        delay: std::time::Duration,
        wake: Option<bevy::winit::EventLoopProxy<WinitUserEvent>>,
    ) -> Self {
        Self(IoTaskPool::get().spawn(async move {
            std::thread::sleep(delay);
            if let Some(wake) = wake {
                let _ = wake.send_event(WinitUserEvent::WakeUp);
            }
        }))
    }
}

impl WriteTask {
    fn spawn(
        request: ProviderArchiveWriteRequest,
        root: PathBuf,
        wake: Option<bevy::winit::EventLoopProxy<WinitUserEvent>>,
    ) -> Self {
        Self(IoTaskPool::get().spawn(async move {
            let result = codex::Reader::at(&root).set_archive(&request.id.0, request.archived);
            if let Some(wake) = wake {
                let _ = wake.send_event(WinitUserEvent::WakeUp);
            }
            result
        }))
    }
}

fn write(
    storage: StorageReads,
    mut requests: MessageReader<ProviderArchiveWriteRequest>,
    tasks: Query<(), With<WriteTask>>,
    queued: Query<
        (
            Entity,
            &EntityTarget<Source>,
            &ArchiveWrite,
            &ProviderKind,
            &ProviderSessionId,
            &vmux_ecs::OperationState,
            &vmux_ecs::Cwd,
            &WriteAttempt,
        ),
        (Without<WriteTask>, Without<Retired>, Without<RetryWake>),
    >,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    mut completed: MessageWriter<ProviderArchiveCompleted>,
    mut commands: Commands,
) {
    let paths = storage.paths();
    let mut source = storage.source(SourceKind::Codex);
    let wake = proxy.as_deref().map(|proxy| (**proxy).clone());
    let mut running = !tasks.is_empty();
    if !running {
        let mut next = None;
        for (entity, parent, request, _, _, state, _, attempt) in &queued {
            if *state != vmux_ecs::OperationState::Pending
                || storage.sources.get(parent.entity()).is_err()
                || attempt
                    .retry_at
                    .is_some_and(|deadline| Instant::now() < deadline)
            {
                continue;
            }
            let priority = (request.revision, entity);
            if next.is_none_or(|previous| priority < previous) {
                next = Some(priority);
            }
        }
        if let Some((_, entity)) = next {
            let (_, _, request, kind, id, _, root, attempt) =
                queued.get(entity).expect("queued archive operation");
            commands.entity(entity).insert((
                vmux_ecs::OperationState::Running,
                WriteTask::spawn(
                    ProviderArchiveWriteRequest {
                        kind: kind.clone(),
                        id: id.clone(),
                        archived: request.archived,
                        revision: request.revision,
                    },
                    root.0.clone(),
                    wake.clone(),
                ),
                WriteAttempt {
                    count: attempt.count + 1,
                    retry_at: None,
                },
            ));
            running = true;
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
                vmux_ecs::Operation::bundle("provider archive").expect("archive operation kind"),
            ))
            .id();
        if !running {
            commands.entity(operation).insert((
                vmux_ecs::OperationState::Running,
                WriteTask::spawn(request.clone(), paths.codex.clone(), wake.clone()),
                WriteAttempt {
                    count: 1,
                    retry_at: None,
                },
            ));
            running = true;
        }
    }
}

fn drain_retry_wakes(mut wakes: Query<(Entity, &mut RetryWake)>, mut commands: Commands) {
    for (entity, mut wake) in &mut wakes {
        if future::block_on(future::poll_once(&mut wake.0)).is_some() {
            commands.entity(entity).remove::<RetryWake>();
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
        Has<WriteTask>,
        Has<RetryWake>,
        Has<NativeDrained>,
    )>,
    mut completed: MessageWriter<ProviderArchiveCompleted>,
    mut commands: Commands,
) {
    for (entity, source, request, kind, id, state, running, retry, drained) in &requests {
        if source.entity() != event.entity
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
        Option<&vmux_session::provider::NativeContext>,
        Has<WriteTask>,
        Has<RetryWake>,
        Has<NativeDrained>,
    )>,
    sources: Query<(), With<Source>>,
    profile: vmux_ecs::profile::CurrentProfile,
    mut completed: MessageWriter<ProviderArchiveCompleted>,
    mut commands: Commands,
) {
    for (entity, source, request, kind, id, state, context, running, retry, drained) in &operations
    {
        if !matches!(
            state,
            vmux_ecs::OperationState::Pending | vmux_ecs::OperationState::Running
        ) {
            continue;
        }
        if sources.contains(source.entity())
            && context.is_none_or(|context| {
                context.matches(profile.entity(), profile.profile(), profile.paths())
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

fn finish(
    mut tasks: Query<(
        Entity,
        &EntityTarget<Source>,
        &ArchiveWrite,
        &ProviderKind,
        &ProviderSessionId,
        &mut WriteTask,
        &WriteAttempt,
        Has<Retired>,
    )>,
    proxy: Option<Res<EventLoopProxyWrapper>>,
    current: ContextReads,
    mut observations: MessageWriter<ArchiveWritten>,
    mut completed: MessageWriter<ProviderArchiveCompleted>,
    mut commands: Commands,
) {
    for (operation, parent, request, kind, id, mut task, attempt, retired) in &mut tasks {
        let Some(result) = future::block_on(future::poll_once(&mut task.0)) else {
            continue;
        };
        let current = !retired && current.matches(operation, parent.entity());
        if current
            && let Err(error) = &result
            && error.retryable
            && attempt.count < 3
        {
            let delay = std::time::Duration::from_millis(40 << (attempt.count.saturating_sub(1)));
            commands
                .entity(operation)
                .insert((
                    vmux_ecs::OperationState::Pending,
                    WriteAttempt {
                        count: attempt.count,
                        retry_at: Some(Instant::now() + delay),
                    },
                    RetryWake::spawn(delay, proxy.as_deref().map(|proxy| (**proxy).clone())),
                ))
                .remove::<WriteTask>();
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
                    commands.entity(parent.entity()).insert(RefreshRequested);
                }
                Err(error) => {
                    bevy::log::warn!("failed to archive Codex session: {}", error.message);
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
            kind: kind.clone(),
            id: id.clone(),
            archived: request.archived,
            revision: request.revision,
            success,
        });
        commands.entity(operation).remove::<WriteTask>();
        if !success {
            commands
                .entity(operation)
                .remove::<vmux_ecs::OperationRetained>();
        }
    }
}
