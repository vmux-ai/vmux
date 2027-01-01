use std::mem;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::prelude::*;
use vmux_api::session::{RemoteEvent, SessionId};
use vmux_contract::session::remote::Reported;
use vmux_ecs::time::Clock;
use vmux_ecs::{OperationRetained, OperationState};

use crate::client::MaterializeAdoptSet;
use crate::client::catalog::{RemoteSessionItem, UpdateSessionItem};
use crate::client::connection::{ConnectionSource, MobileRoot, SourceEpoch, SourceUnauthorized};
use crate::client::io::{
    ApiError, OpenStreamReceipt, ReadStreamEventReceipt, ResetConnectionReceipt, StreamCancel,
    StreamReadOutcome,
};
use crate::client::session::{SelectedSession, SessionGeneration, StreamConnected};

use super::{
    ActiveStreamHandle, StreamNeedsReset, StreamOpenOp, StreamReadOp, StreamReconnect,
    StreamReconnectDeadline, StreamResetOp, StreamSession, StreamSource, StreamTerminalRefusal,
};

pub(super) struct StreamAdoptPlugin;

impl BevyPlugin for StreamAdoptPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<AdoptedStreamEvent>().add_systems(
            PreUpdate,
            (reset, open, read, publish_read_events)
                .chain()
                .in_set(MaterializeAdoptSet),
        );
    }
}

#[derive(Message)]
struct AdoptedStreamEvent {
    session: Entity,
    source: Entity,
    source_epoch: u64,
    event: RemoteEvent,
}

fn reset(
    ops: Populated<(Entity, &StreamResetOp), With<ResetConnectionReceipt>>,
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

fn open(
    mut ops: Populated<(Entity, &StreamOpenOp, &mut OpenStreamReceipt)>,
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
        let outcome = mem::replace(
            &mut receipt.0,
            Err(ApiError::Message("consumed".to_string())),
        );
        let Ok((stream, stream_source, mut active_handle)) = streams.get_mut(op.owner) else {
            if let Ok(mut handle) = outcome {
                let _ = bool::from(&mut handle);
            }
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        let valid_source = sources
            .get(stream_source.0)
            .is_ok_and(|epoch| epoch.0 == op.source_epoch);
        let Ok((generation, mut connected)) = roots.single_mut() else {
            if let Ok(mut handle) = outcome {
                let _ = bool::from(&mut handle);
            }
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        if !valid_source || generation.0 != op.generation || stream.generation != op.generation {
            if let Ok(mut handle) = outcome {
                let _ = bool::from(&mut handle);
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
                    .insert(StreamReconnectDeadline::from((
                        &*clock,
                        StreamReconnect::DELAY,
                    )));
                commands.entity(entity).insert(OperationState::Failed);
            }
        }
    }
}

fn read(
    mut ops: Populated<(Entity, &StreamReadOp, &mut ReadStreamEventReceipt)>,
    mut streams: Query<(&StreamSession, &StreamSource, &mut ActiveStreamHandle)>,
    mut roots: Query<
        (
            &SessionGeneration,
            Option<&SelectedSession>,
            &mut StreamConnected,
        ),
        With<MobileRoot>,
    >,
    sources: Query<&SourceEpoch, With<ConnectionSource>>,
    clock: Res<Clock>,
    mut events: MessageWriter<AdoptedStreamEvent>,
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
        let mut returned_stream = receipt.stream.take();
        let outcome = mem::replace(&mut receipt.outcome, StreamReadOutcome::Canceled);
        let (
            Ok((stream, stream_source, mut active_handle)),
            Ok((generation, selected, mut connected)),
        ) = (streams.get_mut(op.owner), roots.single_mut())
        else {
            if let Some(mut handle) = returned_stream {
                let _ = bool::from(&mut handle);
            }
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        };
        let matches_selection = selected.is_some_and(|sel| sel.0 == stream.session)
            && sources
                .get(stream_source.0)
                .is_ok_and(|epoch| epoch.0 == op.source_epoch)
            && generation.0 == op.generation
            && stream.generation == op.generation;
        if !matches_selection {
            if let Some(mut handle) = returned_stream {
                let _ = bool::from(&mut handle);
            }
            commands.entity(entity).insert(OperationState::Canceled);
            continue;
        }
        let next_state = match outcome {
            StreamReadOutcome::Event(event) => {
                events.write(AdoptedStreamEvent {
                    session: stream.session,
                    source: stream_source.0,
                    source_epoch: op.source_epoch,
                    event,
                });
                active_handle.0 = returned_stream.take();
                OperationState::Succeeded
            }
            StreamReadOutcome::Malformed => {
                tracing::warn!("session event frame malformed");
                active_handle.0 = returned_stream.take();
                OperationState::Succeeded
            }
            StreamReadOutcome::Ended | StreamReadOutcome::Refused(ApiError::Message(_)) => {
                connected.0 = false;
                commands
                    .entity(op.owner)
                    .insert(StreamReconnectDeadline::from((
                        &*clock,
                        StreamReconnect::DELAY,
                    )));
                OperationState::Failed
            }
            StreamReadOutcome::Refused(ApiError::Unauthorized) => {
                connected.0 = false;
                commands.entity(op.owner).insert(StreamTerminalRefusal);
                unauthorized.write(SourceUnauthorized {
                    source: stream_source.0,
                    epoch: op.source_epoch,
                });
                OperationState::Failed
            }
            StreamReadOutcome::Refused(ApiError::NotFound) => {
                connected.0 = false;
                commands.entity(op.owner).insert(StreamTerminalRefusal);
                OperationState::Failed
            }
            StreamReadOutcome::Canceled => OperationState::Canceled,
        };
        if let Some(mut handle) = returned_stream {
            let _ = bool::from(&mut handle);
        }
        commands.entity(entity).insert(next_state);
    }
}

fn publish_read_events(
    mut events: PopulatedMessageReader<AdoptedStreamEvent>,
    sessions: Query<&SessionId, With<RemoteSessionItem>>,
    mut reported: MessageWriter<Reported>,
    mut updates: MessageWriter<UpdateSessionItem>,
) {
    for adopted in events.read() {
        if let RemoteEvent::Session { session } = &adopted.event {
            if sessions
                .get(adopted.session)
                .is_ok_and(|stream_sid| session.id == *stream_sid)
            {
                updates.write(UpdateSessionItem {
                    source: adopted.source,
                    epoch: adopted.source_epoch,
                    session: session.as_ref().clone(),
                });
                reported.write(Reported(adopted.event.clone()));
            }
        } else {
            reported.write(Reported(adopted.event.clone()));
        }
    }
}
