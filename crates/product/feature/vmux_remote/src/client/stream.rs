use std::time::Duration;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::prelude::*;
use vmux_api::session::{RemoteEvent, SessionId};
use vmux_ecs::time::{Clock, Deadline, DeadlinePlugin};
use vmux_ecs::{Operation, OperationRetained, OperationState};
use vmux_session::host::Reported;

use crate::client::catalog::{RemoteSessionItem, UpdateSessionItem};
use crate::client::connection::{
    ActiveConnectionHandle, ConnectionSource, MobileRoot, SourceEpoch, SourceUnauthorized,
};
use crate::client::io::{
    OpenStreamJob, OpenStreamReceipt, ReadStreamEventJob, ReadStreamEventReceipt,
    ResetConnectionJob, ResetConnectionReceipt, StreamCancel, StreamHandle, StreamReadOutcome,
};
use crate::client::session::{
    SelectedSession, SessionGeneration, SessionInvalidateSet, StreamConnected, StreamRestartPending,
};
use crate::client::{DecideSet, InvalidateSet, MaterializeAdoptSet};
use crate::driver::remote::ApiError;

pub(crate) struct MobileStreamPlugin;

impl BevyPlugin for MobileStreamPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<StreamReconnect>::default())
            .add_systems(
                PreUpdate,
                cancel_stale
                    .in_set(InvalidateSet)
                    .after(SessionInvalidateSet),
            )
            .add_systems(
                PreUpdate,
                (adopt_reset, adopt_open, adopt_read)
                    .chain()
                    .in_set(MaterializeAdoptSet),
            )
            .add_systems(
                PreUpdate,
                (ensure_active, advance).chain().in_set(DecideSet),
            );
    }
}

#[derive(Component)]
#[relationship(relationship_target = SessionStreams)]
pub(crate) struct StreamSession {
    source_epoch: u64,
    #[relationship]
    session: Entity,
    generation: u64,
}

#[derive(Component)]
#[relationship_target(relationship = StreamSession)]
pub(crate) struct SessionStreams(Vec<Entity>);

#[derive(Component)]
struct StreamNeedsReset;

#[derive(Component)]
#[relationship(relationship_target = SourceStreams)]
struct StreamSource(Entity);

#[derive(Component)]
#[relationship_target(relationship = StreamSource)]
struct SourceStreams(Vec<Entity>);

#[derive(Component, Default)]
struct ActiveStreamHandle(Option<StreamHandle>);

pub(crate) struct StreamReconnect;

impl StreamReconnect {
    pub(crate) const DELAY: Duration = Duration::from_secs(2);
}

pub(crate) type StreamReconnectDeadline = Deadline<StreamReconnect>;

#[derive(Component)]
pub(crate) struct StreamTerminalRefusal;

#[derive(Component)]
struct StreamResetOp {
    owner: Entity,
    source_epoch: u64,
    generation: u64,
}

#[derive(Component)]
struct StreamOpenOp {
    owner: Entity,
    source_epoch: u64,
    generation: u64,
}

#[derive(Component)]
struct StreamReadOp {
    owner: Entity,
    source_epoch: u64,
    generation: u64,
}

fn cancel_stale(
    roots: Query<(&SessionGeneration, Option<&SelectedSession>), With<MobileRoot>>,
    sources: Query<(Entity, &SourceEpoch), With<ConnectionSource>>,
    mut streams: Query<(
        Entity,
        Option<&StreamSession>,
        Option<&StreamSource>,
        &mut ActiveStreamHandle,
    )>,
    reads: Query<(&StreamReadOp, &StreamCancel)>,
    mut commands: Commands,
) {
    let root_state = roots.single().ok();
    let source_state = sources.single().ok();
    for (entity, stream, stream_source, mut handle) in &mut streams {
        let current = stream.zip(stream_source).is_some_and(|(stream, source)| {
            root_state.is_some_and(|(generation, selected)| {
                selected.is_some_and(|sel| sel.0 == stream.session)
                    && stream.generation == generation.0
            }) && source_state.is_some_and(|(active_source, active_epoch)| {
                source.0 == active_source && stream.source_epoch == active_epoch.0
            })
        });
        if current {
            continue;
        }
        if let Some(mut open_handle) = handle.0.take() {
            open_handle.stop();
        }
        for (read, cancel) in &reads {
            if read.owner == entity {
                StreamHandle::cancel_stream(cancel);
            }
        }
        commands.entity(entity).despawn();
    }
}

#[allow(clippy::type_complexity)]
fn ensure_active(
    roots: Query<
        (
            Entity,
            &SessionGeneration,
            Option<&SelectedSession>,
            Option<&StreamRestartPending>,
        ),
        With<MobileRoot>,
    >,
    sources: Query<(Entity, &SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    streams: Query<(&StreamSession, &StreamSource)>,
    mut commands: Commands,
) {
    let Ok((root, generation, selected, restart_pending)) = roots.single() else {
        return;
    };
    let Some(selected) = selected else {
        return;
    };
    let Ok((source, epoch, active_handle)) = sources.single() else {
        return;
    };
    if active_handle.0.is_none() {
        return;
    }
    let already_exists = streams.iter().any(|(stream, stream_source)| {
        stream_source.0 == source
            && stream.source_epoch == epoch.0
            && stream.generation == generation.0
            && stream.session == selected.0
    });
    if already_exists {
        return;
    }
    let needs_reset = restart_pending.is_some();
    if needs_reset {
        commands.entity(root).remove::<StreamRestartPending>();
    }
    let mut stream_entity = commands.spawn((
        ChildOf(root),
        StreamSource(source),
        StreamSession {
            source_epoch: epoch.0,
            session: selected.0,
            generation: generation.0,
        },
        ActiveStreamHandle::default(),
    ));
    if needs_reset {
        stream_entity.insert(StreamNeedsReset);
    }
}

type AdvanceStreamQuery<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        &'static StreamSession,
        &'static StreamSource,
        Has<StreamNeedsReset>,
        &'static mut ActiveStreamHandle,
        Option<&'static StreamReconnectDeadline>,
        Option<&'static StreamTerminalRefusal>,
    ),
>;

#[allow(clippy::too_many_arguments)]
fn advance(
    mut streams: AdvanceStreamQuery,
    sessions: Query<&SessionId, With<RemoteSessionItem>>,
    sources: Query<(&SourceEpoch, &ActiveConnectionHandle), With<ConnectionSource>>,
    resets: Query<&StreamResetOp>,
    opens: Query<&StreamOpenOp>,
    reads: Query<&StreamReadOp>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for (owner, stream, stream_source, needs_reset, mut handle, deadline, terminal) in &mut streams
    {
        if terminal.is_some() {
            continue;
        }
        let Ok((epoch, active_handle)) = sources.get(stream_source.0) else {
            continue;
        };
        if epoch.0 != stream.source_epoch {
            continue;
        }
        let Some(conn_handle) = active_handle.0.clone() else {
            continue;
        };
        if needs_reset {
            if resets.iter().any(|op| op.owner == owner) {
                continue;
            }
            commands.spawn((
                Operation::bundle("mobile.stream.reset").unwrap().running(),
                OperationRetained,
                StreamResetOp {
                    owner,
                    source_epoch: stream.source_epoch,
                    generation: stream.generation,
                },
                ResetConnectionJob {
                    handle: conn_handle,
                },
            ));
            continue;
        }
        if let Some(stream_handle) = handle.0.take() {
            if reads.iter().any(|op| op.owner == owner) {
                handle.0 = Some(stream_handle);
                continue;
            }
            let cancel = StreamCancel::default();
            commands.spawn((
                Operation::bundle("mobile.stream.read").unwrap().running(),
                OperationRetained,
                StreamReadOp {
                    owner,
                    source_epoch: stream.source_epoch,
                    generation: stream.generation,
                },
                cancel,
                ReadStreamEventJob {
                    stream: Some(stream_handle),
                },
            ));
            continue;
        }
        if reads.iter().any(|op| op.owner == owner) || opens.iter().any(|op| op.owner == owner) {
            continue;
        }
        let Ok(session_id) = sessions.get(stream.session) else {
            continue;
        };
        if let Some(wait_until) = deadline {
            if !vmux_ecs::time::DeadlineOps(wait_until).is_due(&clock) {
                continue;
            }
            commands.entity(owner).remove::<StreamReconnectDeadline>();
        }
        commands.spawn((
            Operation::bundle("mobile.stream.open").unwrap().running(),
            OperationRetained,
            StreamOpenOp {
                owner,
                source_epoch: stream.source_epoch,
                generation: stream.generation,
            },
            OpenStreamJob {
                handle: conn_handle,
                sid: session_id.clone(),
            },
        ));
    }
}

fn adopt_reset(
    ops: Query<(Entity, &StreamResetOp), With<ResetConnectionReceipt>>,
    streams: Query<&StreamSession>,
    mut commands: Commands,
) {
    for (entity, op) in &ops {
        commands
            .entity(entity)
            .remove::<(ResetConnectionReceipt, StreamResetOp, OperationRetained)>()
            .insert(OperationState::Succeeded);
        if let Ok(stream) = streams.get(op.owner)
            && stream.source_epoch == op.source_epoch
            && stream.generation == op.generation
        {
            commands.entity(op.owner).remove::<StreamNeedsReset>();
        }
    }
}

fn adopt_open(
    mut ops: Query<(Entity, &StreamOpenOp, &mut OpenStreamReceipt)>,
    mut streams: Query<(&StreamSession, &StreamSource, &mut ActiveStreamHandle)>,
    mut roots: Query<(&SessionGeneration, &mut StreamConnected), With<MobileRoot>>,
    sources: Query<&SourceEpoch, With<ConnectionSource>>,
    clock: Res<Clock>,
    mut unauthorized: MessageWriter<SourceUnauthorized>,
    mut commands: Commands,
) {
    for (entity, op, mut receipt) in &mut ops {
        commands
            .entity(entity)
            .remove::<(OpenStreamReceipt, StreamOpenOp, OperationRetained)>();
        let outcome = std::mem::replace(
            &mut receipt.0,
            Err(ApiError::Message("consumed".to_string())),
        );
        let Ok((stream, stream_source, mut active_handle)) = streams.get_mut(op.owner) else {
            if let Ok(mut handle) = outcome {
                handle.stop();
            }
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        let valid_source = sources
            .get(stream_source.0)
            .is_ok_and(|epoch| epoch.0 == op.source_epoch);
        let Ok((generation, mut connected)) = roots.single_mut() else {
            if let Ok(mut handle) = outcome {
                handle.stop();
            }
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        if !valid_source || generation.0 != op.generation || stream.generation != op.generation {
            if let Ok(mut handle) = outcome {
                handle.stop();
            }
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        match outcome {
            Ok(handle) => {
                connected.0 = true;
                active_handle.0 = Some(handle);
                commands.entity(entity).insert(OperationState::Succeeded);
            }
            Err(ApiError::Unauthorized) => {
                connected.0 = false;
                commands.entity(op.owner).insert(StreamTerminalRefusal);
                unauthorized.write(SourceUnauthorized {
                    source: stream_source.0,
                    epoch: op.source_epoch,
                });
                commands.entity(entity).insert(OperationState::Failed);
            }
            Err(ApiError::NotFound) => {
                connected.0 = false;
                commands.entity(op.owner).insert(StreamTerminalRefusal);
                commands.entity(entity).insert(OperationState::Failed);
            }
            Err(_) => {
                connected.0 = false;
                commands
                    .entity(op.owner)
                    .insert(StreamReconnectDeadline::after(
                        &clock,
                        StreamReconnect::DELAY,
                    ));
                commands.entity(entity).insert(OperationState::Failed);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn adopt_read(
    mut ops: Query<(Entity, &StreamReadOp, &mut ReadStreamEventReceipt)>,
    mut streams: Query<(&StreamSession, &StreamSource, &mut ActiveStreamHandle)>,
    mut roots: Query<
        (
            &SessionGeneration,
            Option<&SelectedSession>,
            &mut StreamConnected,
        ),
        With<MobileRoot>,
    >,
    sessions: Query<&SessionId, With<RemoteSessionItem>>,
    sources: Query<&SourceEpoch, With<ConnectionSource>>,
    clock: Res<Clock>,
    mut reported: MessageWriter<Reported>,
    mut updates: MessageWriter<UpdateSessionItem>,
    mut unauthorized: MessageWriter<SourceUnauthorized>,
    mut commands: Commands,
) {
    for (entity, op, mut receipt) in &mut ops {
        commands.entity(entity).remove::<(
            ReadStreamEventReceipt,
            StreamReadOp,
            StreamCancel,
            OperationRetained,
        )>();
        let returned_stream = receipt.stream.take();
        let outcome = std::mem::replace(&mut receipt.outcome, StreamReadOutcome::Canceled);
        let (
            Ok((stream, stream_source, mut active_handle)),
            Ok((generation, selected, mut connected)),
        ) = (streams.get_mut(op.owner), roots.single_mut())
        else {
            if let Some(mut handle) = returned_stream {
                handle.stop();
            }
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        let valid_source = sources
            .get(stream_source.0)
            .is_ok_and(|epoch| epoch.0 == op.source_epoch);
        let matches_selection = selected.is_some_and(|sel| sel.0 == stream.session)
            && valid_source
            && generation.0 == op.generation
            && stream.generation == op.generation;
        if !matches_selection {
            if let Some(mut handle) = returned_stream {
                handle.stop();
            }
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        match outcome {
            StreamReadOutcome::Event(event) => {
                if let RemoteEvent::Session { session } = &event {
                    if sessions
                        .get(stream.session)
                        .is_ok_and(|stream_sid| session.id == *stream_sid)
                    {
                        updates.write(UpdateSessionItem {
                            source: stream_source.0,
                            epoch: op.source_epoch,
                            session: session.as_ref().clone(),
                        });
                        reported.write(Reported(event));
                    }
                } else {
                    reported.write(Reported(event));
                }
                active_handle.0 = returned_stream;
                commands.entity(entity).insert(OperationState::Succeeded);
            }
            StreamReadOutcome::Malformed => {
                tracing::warn!("session event frame malformed");
                active_handle.0 = returned_stream;
                commands.entity(entity).insert(OperationState::Succeeded);
            }
            StreamReadOutcome::Ended | StreamReadOutcome::Refused(ApiError::Message(_)) => {
                if let Some(mut handle) = returned_stream {
                    handle.stop();
                }
                connected.0 = false;
                commands
                    .entity(op.owner)
                    .insert(StreamReconnectDeadline::after(
                        &clock,
                        StreamReconnect::DELAY,
                    ));
                commands.entity(entity).insert(OperationState::Failed);
            }
            StreamReadOutcome::Refused(ApiError::Unauthorized) => {
                if let Some(mut handle) = returned_stream {
                    handle.stop();
                }
                connected.0 = false;
                commands.entity(op.owner).insert(StreamTerminalRefusal);
                unauthorized.write(SourceUnauthorized {
                    source: stream_source.0,
                    epoch: op.source_epoch,
                });
                commands.entity(entity).insert(OperationState::Failed);
            }
            StreamReadOutcome::Refused(ApiError::NotFound) => {
                if let Some(mut handle) = returned_stream {
                    handle.stop();
                }
                connected.0 = false;
                commands.entity(op.owner).insert(StreamTerminalRefusal);
                commands.entity(entity).insert(OperationState::Failed);
            }
            StreamReadOutcome::Canceled => {
                if let Some(mut handle) = returned_stream {
                    handle.stop();
                }
                commands.entity(entity).insert(OperationState::Canceled);
            }
        }
    }
}
