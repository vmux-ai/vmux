use std::marker::PhantomData;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::QuerySet;

#[vmux_ecs::phantom_default]
pub struct OptimisticMutationPlugin<T: Clone + Send + Sync + 'static>(PhantomData<fn() -> T>);

impl<T: Clone + Send + Sync + 'static> Plugin for OptimisticMutationPlugin<T> {
    fn build(&self, app: &mut App) {
        app.add_message::<ApplyOptimisticRequest<T>>()
            .add_message::<CommitOptimisticRequest>()
            .add_message::<RollbackOptimisticRequest>()
            .add_message::<OptimisticRolledBack>()
            .add_message::<OptimisticCommitted>()
            .add_systems(
                Update,
                (apply::<T>, commit::<T>, rollback::<T>)
                    .chain()
                    .in_set(QuerySet::Reconcile),
            );
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct OptimisticState<T: Clone + Send + Sync + 'static> {
    pub confirmed: T,
    pub pending: Option<T>,
    pub pending_id: Option<u64>,
}

impl<T: Clone + Send + Sync + 'static> From<T> for OptimisticState<T> {
    fn from(confirmed: T) -> Self {
        Self {
            confirmed,
            pending: None,
            pending_id: None,
        }
    }
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct ApplyOptimisticRequest<T: Clone + Send + Sync + 'static> {
    pub target: Entity,
    pub mutation_id: u64,
    pub value: T,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CommitOptimisticRequest {
    pub target: Entity,
    pub mutation_id: u64,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RollbackOptimisticRequest {
    pub target: Entity,
    pub mutation_id: u64,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OptimisticRolledBack {
    pub target: Entity,
    pub mutation_id: u64,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct OptimisticCommitted {
    pub target: Entity,
    pub mutation_id: u64,
}

fn apply<T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<ApplyOptimisticRequest<T>>,
    mut states: Query<&mut OptimisticState<T>>,
) {
    for request in requests.read() {
        let Ok(mut state) = states.get_mut(request.target) else {
            continue;
        };
        state.pending = Some(request.value.clone());
        state.pending_id = Some(request.mutation_id);
    }
}

fn commit<T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<CommitOptimisticRequest>,
    mut states: Query<&mut OptimisticState<T>>,
    mut committed: MessageWriter<OptimisticCommitted>,
) {
    for request in requests.read() {
        let Ok(mut state) = states.get_mut(request.target) else {
            continue;
        };
        if state.pending_id != Some(request.mutation_id) {
            continue;
        }
        if let Some(pending) = state.pending.take() {
            state.confirmed = pending;
            state.pending_id = None;
            committed.write(OptimisticCommitted {
                target: request.target,
                mutation_id: request.mutation_id,
            });
        }
    }
}

fn rollback<T: Clone + Send + Sync + 'static>(
    mut requests: MessageReader<RollbackOptimisticRequest>,
    mut states: Query<&mut OptimisticState<T>>,
    mut rolled_back: MessageWriter<OptimisticRolledBack>,
) {
    for request in requests.read() {
        let Ok(mut state) = states.get_mut(request.target) else {
            continue;
        };
        if state.pending_id != Some(request.mutation_id) {
            continue;
        }
        state.pending = None;
        state.pending_id = None;
        rolled_back.write(OptimisticRolledBack {
            target: request.target,
            mutation_id: request.mutation_id,
        });
    }
}
