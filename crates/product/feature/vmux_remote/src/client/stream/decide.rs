use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::prelude::*;
use vmux_api::session::SessionId;
use vmux_ecs::time::Clock;
use vmux_ecs::{Operation, OperationRetained};

use crate::client::DecideSet;
use crate::client::catalog::RemoteSessionItem;
use crate::client::connection::{
    ActiveConnectionHandle, ConnectionSource, MobileRoot, SourceEpoch,
};
use crate::client::io::{OpenStreamJob, ReadStreamEventJob, ResetConnectionJob, StreamCancel};
use crate::client::session::{SelectedSession, SessionGeneration, StreamRestartPending};

use super::{
    ActiveStreamHandle, StreamNeedsReset, StreamOpenOp, StreamReadOp, StreamReconnectDeadline,
    StreamResetOp, StreamSession, StreamSource, StreamTerminalRefusal,
};

pub(super) struct StreamDecidePlugin;

impl BevyPlugin for StreamDecidePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            PreUpdate,
            (ensure_active, advance).chain().in_set(DecideSet),
        );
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
            if clock.now() < wait_until.at {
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
