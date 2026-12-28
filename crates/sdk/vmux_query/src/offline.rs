use std::collections::{BTreeMap, VecDeque};
use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::QuerySet;

const DEFAULT_MAX_LEN: usize = 64;

#[vmux_ecs::phantom_default]
pub struct OfflineQueuePlugin<T: Clone + Send + Sync + 'static>(PhantomData<fn() -> T>);

impl<T: Clone + Send + Sync + 'static> Plugin for OfflineQueuePlugin<T> {
    fn build(&self, app: &mut App) {
        app.add_message::<EnqueueMutationRequest<T>>()
            .add_message::<FlushMutation<T>>()
            .add_message::<OfflineQueueOverflow>()
            .add_systems(
                Update,
                (drain_online::<T>, enqueue::<T>)
                    .chain()
                    .in_set(QuerySet::Dispatch),
            );
    }
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ConnectivityState {
    #[default]
    Online,
    Offline,
}

#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct OfflineMutationQueue<T: Clone + Send + Sync + 'static> {
    pub pending: VecDeque<T>,
    pub max_len: usize,
}

impl<T: Clone + Send + Sync + 'static> Default for OfflineMutationQueue<T> {
    fn default() -> Self {
        Self {
            pending: VecDeque::new(),
            max_len: DEFAULT_MAX_LEN,
        }
    }
}

impl<T: Clone + Send + Sync + 'static> From<usize> for OfflineMutationQueue<T> {
    fn from(max_len: usize) -> Self {
        Self {
            pending: VecDeque::new(),
            max_len,
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct EnqueueMutationRequest<T: Clone + Send + Sync + 'static> {
    pub target: Entity,
    pub payload: T,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct FlushMutation<T: Clone + Send + Sync + 'static> {
    pub target: Entity,
    pub payload: T,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OfflineQueueOverflow {
    pub target: Entity,
    pub dropped_count: usize,
}

fn drain_online<T: Clone + Send + Sync + 'static>(
    mut queues: Query<(
        Entity,
        Option<&ConnectivityState>,
        &mut OfflineMutationQueue<T>,
    )>,
    mut flush: MessageWriter<FlushMutation<T>>,
) {
    for (target, connectivity, mut queue) in &mut queues {
        if connectivity.copied().unwrap_or_default() != ConnectivityState::Online {
            continue;
        }
        while let Some(payload) = queue.pending.pop_front() {
            flush.write(FlushMutation { target, payload });
        }
    }
}

fn enqueue<T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<EnqueueMutationRequest<T>>,
    mut queues: Query<(Option<&ConnectivityState>, &mut OfflineMutationQueue<T>)>,
    mut flush: MessageWriter<FlushMutation<T>>,
    mut overflow: MessageWriter<OfflineQueueOverflow>,
) {
    let mut dropped: BTreeMap<Entity, usize> = BTreeMap::new();
    for request in requests.read() {
        let Ok((connectivity, mut queue)) = queues.get_mut(request.target) else {
            continue;
        };
        match connectivity.copied().unwrap_or_default() {
            ConnectivityState::Online => {
                while let Some(payload) = queue.pending.pop_front() {
                    flush.write(FlushMutation {
                        target: request.target,
                        payload,
                    });
                }
                flush.write(FlushMutation {
                    target: request.target,
                    payload: request.payload.clone(),
                });
            }
            ConnectivityState::Offline => {
                if queue.pending.len() < queue.max_len {
                    queue.pending.push_back(request.payload.clone());
                } else {
                    let count = dropped.entry(request.target).or_insert(0);
                    *count = count.saturating_add(1);
                }
            }
        }
    }
    for (target, dropped_count) in dropped {
        overflow.write(OfflineQueueOverflow {
            target,
            dropped_count,
        });
    }
}
