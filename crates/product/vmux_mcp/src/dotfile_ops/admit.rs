use std::marker::PhantomData;

use bevy::prelude::*;
use vmux_ecs::{Operation, OperationRetained, OperationState, OperationTarget};

use super::{
    Accepted, Before, Captured, EntryCount, Failure, Loaded, Loading, NativePaths, Rollback,
    Saving, SharedReadLease, Stage, Work,
};
use crate::dotfiles::{
    AdoptDotfile, ApplyEnabledDotfiles, DisableDotfilePackage, DiscoverDotfilePackages,
    ImportAvailableDotfiles, LinkDotfilePackage, PlanDotfilePackage, UnlinkDotfilePackage,
};
use vmux_tool::storage::{ReadRequest, ReadResult, StoreLease};
use vmux_tool::{
    ExternalToolOperation, ToolOperationFailed, ToolOperationFinished, ToolStore,
    ToolStoreOperation, ToolStoreTarget,
};

pub(super) struct AdmitPlugin;

impl Plugin for AdmitPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                (
                    accept::<PlanDotfilePackage>,
                    accept::<DiscoverDotfilePackages>,
                    accept::<LinkDotfilePackage>,
                    accept::<DisableDotfilePackage>,
                    accept::<UnlinkDotfilePackage>,
                    accept::<ApplyEnabledDotfiles>,
                    accept::<ImportAvailableDotfiles>,
                    accept::<AdoptDotfile>,
                ),
                (
                    cancel::<PlanDotfilePackage>,
                    cancel::<DiscoverDotfilePackages>,
                    cancel::<LinkDotfilePackage>,
                    cancel::<DisableDotfilePackage>,
                    cancel::<UnlinkDotfilePackage>,
                    cancel::<ApplyEnabledDotfiles>,
                    cancel::<ImportAvailableDotfiles>,
                    cancel::<AdoptDotfile>,
                ),
                begin,
                loaded,
            )
                .chain()
                .in_set(Stage::Admit),
        );
    }
}

fn accept<R: Component + Clone + PartialEq>(
    requests: Query<
        (
            Entity,
            &R,
            Option<&ToolStoreTarget>,
            Option<&ToolStore>,
            Option<&OperationState>,
            Has<OperationRetained>,
            Option<(&SharedReadLease, &StoreLease)>,
        ),
        (Without<Accepted<R>>, Without<ToolOperationFinished>),
    >,
    stores: Query<&ToolStore>,
    mut commands: Commands,
) {
    for (entity, request, target, direct, state, retained, shared) in &requests {
        if state.is_some_and(|state| {
            !matches!(state, OperationState::Pending | OperationState::Running)
        }) {
            continue;
        }
        let source = match target {
            Some(target) => stores.get(vmux_ecs::EntityTargetOps(*target).entity()).ok(),
            None => direct,
        };
        let Some(store) = source else {
            commands.entity(entity).insert((
                ToolOperationFailed("tool store is unavailable".into()),
                ToolOperationFinished,
            ));
            continue;
        };
        let read_only = std::any::TypeId::of::<R>() == std::any::TypeId::of::<PlanDotfilePackage>()
            || std::any::TypeId::of::<R>() == std::any::TypeId::of::<DiscoverDotfilePackages>();
        if let Some((shared, lease)) = shared
            && (!read_only || shared.store != *store || !lease._lease.matches(store))
        {
            commands.entity(entity).insert((
                ToolOperationFailed(
                    "dotfile read lease does not match the accepted request".into(),
                ),
                ToolOperationFinished,
            ));
            continue;
        }
        let paths = match NativePaths::capture(store) {
            Ok(paths) => paths,
            Err(error) => {
                commands
                    .entity(entity)
                    .insert((ToolOperationFailed(error), ToolOperationFinished));
                continue;
            }
        };
        let mut observation = commands.spawn((
            Name::new("Observe dotfile operation"),
            paths,
            Operation::bundle("tool.dotfile.observe").unwrap(),
            OperationRetained,
            OperationTarget::new(entity),
            Work {
                requester: entity,
                store: target.map(|target| vmux_ecs::EntityTargetOps(*target).entity()),
                retained,
            },
            store.clone(),
            Captured(request.clone()),
            EntryCount::default(),
        ));
        if let Some((_, lease)) = shared {
            observation.insert(lease.clone());
        }
        commands
            .entity(entity)
            .insert((
                Accepted::<R>(PhantomData),
                ToolStoreOperation,
                OperationRetained,
            ))
            .remove::<ExternalToolOperation>();
    }
}

fn cancel<R: Component + Clone + PartialEq>(
    work: Query<(
        Entity,
        &Work,
        &Captured<R>,
        &ToolStore,
        &OperationState,
        Has<Saving>,
        Has<Rollback>,
        Has<Failure>,
    )>,
    requests: Query<(
        Option<&R>,
        Option<&ToolStoreTarget>,
        Option<&ToolStore>,
        Option<&OperationState>,
    )>,
    stores: Query<&ToolStore>,
    mut commands: Commands,
) {
    for (entity, original, captured, store, state, saving, rolling_back, failed) in &work {
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            continue;
        }
        let valid =
            requests
                .get(original.requester)
                .is_ok_and(|(request, target, direct, state)| {
                    request == Some(&captured.0)
                        && state.is_none_or(|state| {
                            matches!(state, OperationState::Pending | OperationState::Running)
                        })
                        && match original.store {
                            Some(source) => {
                                target.is_some_and(|target| {
                                    vmux_ecs::EntityTargetOps(*target).entity() == source
                                }) && stores.get(source).ok() == Some(store)
                            }
                            None => target.is_none() && direct == Some(store),
                        }
                });
        if !valid && !rolling_back && !failed {
            let mut work = commands.entity(entity);
            work.insert(Failure("dotfile operation source changed".into()));
            if !saving {
                work.insert(OperationState::Canceled);
            }
        }
    }
}

fn begin(
    work: Query<
        (
            Entity,
            &Work,
            &ToolStore,
            &OperationState,
            Option<&StoreLease>,
        ),
        (Without<Loading>, Without<Loaded>, Without<Failure>),
    >,
    wake: Option<Res<vmux_ecs::JobWake>>,
    mut commands: Commands,
) {
    for (entity, original, store, state, captured_lease) in &work {
        if *state != OperationState::Pending {
            continue;
        }
        if let Some(wake) = &wake {
            vmux_tool::ToolStoreOps(store).bind_waker(wake.0.clone());
        }
        let lease = match captured_lease {
            Some(lease) if lease._lease.matches(store) => lease.clone(),
            Some(_) => {
                commands.entity(entity).insert(Failure(
                    "dotfile shared lease does not match the store".into(),
                ));
                continue;
            }
            None => {
                let Some(lease) = vmux_tool::ToolStoreOps(store).lease() else {
                    continue;
                };
                StoreLease { _lease: lease }
            }
        };
        commands.entity(entity).insert((
            Loading,
            lease,
            ReadRequest { retain_lease: true },
            OperationState::Running,
        ));
        if let Ok(mut requester) = commands.get_entity(original.requester) {
            requester.insert(OperationState::Running);
        }
    }
}

fn loaded(
    work: Query<(Entity, &OperationState, &ReadResult), With<Loading>>,
    mut commands: Commands,
) {
    for (entity, state, result) in &work {
        commands.entity(entity).remove::<(Loading, ReadResult)>();
        if *state != OperationState::Running {
            continue;
        }
        match &result.0 {
            Ok(manifest) => {
                commands
                    .entity(entity)
                    .insert((Loaded, Before(manifest.clone())));
            }
            Err(error) => {
                commands.entity(entity).insert(Failure(error.clone()));
            }
        }
    }
}
