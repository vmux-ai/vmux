use bevy::app::{App, Plugin, Update};
use bevy::ecs::prelude::*;
use vmux_ecs::OperationState;

use super::{
    Accepted, Clock, FoldSet, LoadCompleted, LoadRequest, Loaded, Loading, Phase, Record, Reload,
    Retry, RetryRequest, Root, Saving, Scope, State,
};

pub(super) struct RestorePlugin;

impl Plugin for RestorePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (retry, reset, cancel, restore)
                .chain()
                .in_set(FoldSet::Restore),
        );
    }
}

fn retry(
    mut requests: MessageReader<RetryRequest>,
    roots: Query<(&Root, &Scope, &State)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let ticket = &request.0;
        let Ok((root, scope, state)) = roots.get(ticket.owner) else {
            continue;
        };
        if root.0 != ticket.path || scope.0 != *ticket {
            continue;
        }
        if vmux_ecs::store::StateOps(state).phase() == Phase::Failed {
            commands.entity(ticket.owner).insert(Reload);
        } else {
            commands.entity(ticket.owner).insert(Retry);
        }
    }
}

type ResetRoots<'w, 's> = Query<
    'w,
    's,
    (
        Entity,
        Ref<'static, Root>,
        Option<&'static Scope>,
        Has<Reload>,
    ),
>;

fn reset(
    roots: ResetRoots,
    records: Query<(Entity, &ChildOf), With<Record>>,
    mut clock: ResMut<Clock>,
    mut loads: MessageWriter<LoadRequest>,
    mut commands: Commands,
) {
    for (owner, root, scope, reload) in &roots {
        if !reload && !root.is_changed() && scope.is_some_and(|scope| scope.0.path == root.0) {
            continue;
        }
        for (entity, parent) in &records {
            if parent.parent() == owner {
                commands.entity(entity).despawn();
            }
        }
        let ticket = vmux_ecs::store::StoreTicketIssuer(&mut clock).issue(owner, root.0.clone());
        let mut state = State::default();
        vmux_ecs::store::StateMut(&mut state).materialize();
        commands
            .entity(owner)
            .remove::<(Loaded, Saving, Retry, Reload)>()
            .insert((state, Scope(ticket.clone()), Loading(ticket.clone())));
        loads.write(LoadRequest(ticket));
    }
}

fn cancel(
    roots: Query<(&Root, &Scope)>,
    mut operations: Query<(Entity, &Accepted, &mut OperationState)>,
    mut commands: Commands,
) {
    for (entity, accepted, mut state) in &mut operations {
        let ticket = &accepted.0;
        if roots
            .get(ticket.owner)
            .is_ok_and(|(root, scope)| root.0 == ticket.path && scope.0 == *ticket)
        {
            continue;
        }
        if matches!(*state, OperationState::Pending | OperationState::Running) {
            *state = OperationState::Canceled;
        }
        commands.entity(entity).remove::<Accepted>();
    }
}

fn restore(
    mut completed: MessageReader<LoadCompleted>,
    mut roots: Query<(&Root, &Scope, &Loading, &mut State)>,
    mut commands: Commands,
) {
    for completion in completed.read() {
        let ticket = &completion.ticket;
        let Ok((root, scope, loading, mut state)) = roots.get_mut(ticket.owner) else {
            continue;
        };
        if root.0 != ticket.path || scope.0 != *ticket || loading.0 != *ticket {
            continue;
        }
        commands.entity(ticket.owner).remove::<Loading>();
        match &completion.result {
            Ok(snapshot) => {
                for (path, collapsed) in &snapshot.files {
                    commands.spawn((
                        Record,
                        super::FileId(path.into()),
                        super::Collapsed(collapsed.iter().copied().collect()),
                        ChildOf(ticket.owner),
                    ));
                }
                vmux_ecs::store::StateMut(&mut state).ready();
                commands.entity(ticket.owner).insert(Loaded);
            }
            Err(error) => vmux_ecs::store::StateMut(&mut state).fail(error.clone()),
        }
    }
}
