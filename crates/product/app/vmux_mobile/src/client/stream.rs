use std::time::Duration;

use bevy_app::{App, Plugin as BevyPlugin, PreUpdate};
use bevy_ecs::prelude::*;
use vmux_ecs::time::{Deadline, DeadlinePlugin};

use crate::client::InvalidateSet;
use crate::client::connection::{ConnectionSource, MobileRoot, SourceEpoch};
use crate::client::io::{StreamCancel, StreamHandle};
use crate::client::session::{SelectedSession, SessionGeneration, SessionInvalidateSet};

mod adopt;
mod decide;

pub(crate) struct MobileStreamPlugin;

impl BevyPlugin for MobileStreamPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            DeadlinePlugin::<StreamReconnect>::default(),
            adopt::StreamAdoptPlugin,
            decide::StreamDecidePlugin,
        ))
        .add_systems(
            PreUpdate,
            cancel_stale
                .in_set(InvalidateSet)
                .after(SessionInvalidateSet),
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
    mut streams: Populated<(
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
            let _ = bool::from(&mut open_handle);
        }
        for (read, cancel) in &reads {
            if read.owner == entity {
                let _ = bool::from(cancel);
            }
        }
        commands.entity(entity).despawn();
    }
}
