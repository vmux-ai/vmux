use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::Command;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget};

use super::{
    Accepted, Before, CapturedAdoptPath, CapturedKind, CapturedPackage, EntryCount, Failure,
    Loaded, Loading, NativePaths, Rollback, Saving, SharedReadLease, Stage, Work,
};
use crate::dotfiles::{
    AdoptDotfile, ApplyEnabledDotfiles, DisableDotfilePackage, DiscoverDotfilePackages,
    ImportAvailableDotfiles, LinkDotfilePackage, PlanDotfilePackage, UnlinkDotfilePackage,
};
use vmux_tool::storage::{ReadOutcome, ReadSpec, StoreLease};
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
                    accept_plan,
                    accept_unit::<DiscoverDotfilePackages>,
                    accept_link,
                    accept_disable,
                    accept_unlink,
                    accept_unit::<ApplyEnabledDotfiles>,
                    accept_unit::<ImportAvailableDotfiles>,
                    accept_adopt,
                ),
                (
                    cancel_plan,
                    cancel_unit::<DiscoverDotfilePackages>,
                    cancel_link,
                    cancel_disable,
                    cancel_unlink,
                    cancel_unit::<ApplyEnabledDotfiles>,
                    cancel_unit::<ImportAvailableDotfiles>,
                    cancel_adopt,
                ),
                begin,
                loaded,
            )
                .chain()
                .in_set(Stage::Admit),
        );
    }
}

type PendingRequestFilter<R> = (Without<Accepted<R>>, Without<ToolOperationFinished>);

type ActiveWorkData<C = ()> = (
    Entity,
    &'static Work,
    C,
    &'static ToolStore,
    &'static OperationState,
    Has<Saving>,
    Has<Rollback>,
    Has<Failure>,
);

struct AdmitDotfile<R: Component, B: Bundle> {
    entity: Entity,
    read_only: bool,
    extra: B,
    marker: PhantomData<fn() -> R>,
}

impl<R: Component, B: Bundle> Command for AdmitDotfile<R, B> {
    type Out = ();

    fn apply(self, world: &mut World) {
        let Ok(entity_ref) = world.get_entity(self.entity) else {
            return;
        };
        if entity_ref.get::<OperationState>().is_some_and(|state| {
            !matches!(state, OperationState::Pending | OperationState::Running)
        }) {
            return;
        }
        let target = entity_ref.get::<ToolStoreTarget>().copied();
        let direct = entity_ref.get::<ToolStore>().cloned();
        let retained = entity_ref.contains::<OperationRetained>();
        let shared = entity_ref
            .get::<SharedReadLease>()
            .zip(entity_ref.get::<StoreLease>())
            .map(|(shared, lease)| (shared.store.clone(), lease.clone()));
        let store = match target {
            Some(target) => world
                .get::<ToolStore>(vmux_ecs::EntityTargetOps(target).entity())
                .cloned(),
            None => direct,
        };
        let Some(store) = store else {
            world.entity_mut(self.entity).insert((
                ToolOperationFailed("tool store is unavailable".into()),
                ToolOperationFinished,
            ));
            return;
        };
        if let Some((shared_store, lease)) = &shared
            && (!self.read_only
                || *shared_store != store
                || !store.execution.owns_lease(&lease._lease))
        {
            world.entity_mut(self.entity).insert((
                ToolOperationFailed(
                    "dotfile read lease does not match the accepted request".into(),
                ),
                ToolOperationFinished,
            ));
            return;
        }
        let paths = match NativePaths::capture(&store) {
            Ok(paths) => paths,
            Err(error) => {
                world
                    .entity_mut(self.entity)
                    .insert((ToolOperationFailed(error), ToolOperationFinished));
                return;
            }
        };
        let mut observation = world.spawn((
            Name::new("Observe dotfile operation"),
            paths,
            OperationBundle::named("tool.dotfile.observe"),
            OperationRetained,
            OperationTarget::new(self.entity),
            Work {
                requester: self.entity,
                store: target.map(|target| vmux_ecs::EntityTargetOps(target).entity()),
                retained,
            },
            store,
            CapturedKind::<R>(PhantomData),
            EntryCount::default(),
            self.extra,
        ));
        if let Some((_, lease)) = shared {
            observation.insert(lease);
        }
        world
            .entity_mut(self.entity)
            .insert((
                Accepted::<R>(PhantomData),
                ToolStoreOperation,
                OperationRetained,
            ))
            .remove::<ExternalToolOperation>();
    }
}

struct CancelDotfile {
    entity: Entity,
    requester: Entity,
    expected_store: Option<Entity>,
    store: ToolStore,
    request_matches: bool,
    saving: bool,
}

impl Command for CancelDotfile {
    type Out = ();

    fn apply(self, world: &mut World) {
        let valid = self.request_matches
            && world.get_entity(self.requester).ok().is_some_and(|source| {
                source.get::<OperationState>().is_none_or(|state| {
                    matches!(state, OperationState::Pending | OperationState::Running)
                }) && match self.expected_store {
                    Some(expected) => {
                        source.get::<ToolStoreTarget>().is_some_and(|target| {
                            vmux_ecs::EntityTargetOps(*target).entity() == expected
                        }) && world.get::<ToolStore>(expected) == Some(&self.store)
                    }
                    None => {
                        source.get::<ToolStoreTarget>().is_none()
                            && source.get::<ToolStore>() == Some(&self.store)
                    }
                }
            });
        if !valid && let Ok(mut work) = world.get_entity_mut(self.entity) {
            work.insert(Failure("dotfile operation source changed".into()));
            if !self.saving {
                work.insert(OperationState::Canceled);
            }
        }
    }
}

fn accept_unit<R: Component>(
    requests: Query<Entity, (With<R>, PendingRequestFilter<R>)>,
    mut commands: Commands,
) {
    let read_only =
        std::any::TypeId::of::<R>() == std::any::TypeId::of::<DiscoverDotfilePackages>();
    for entity in &requests {
        commands.queue(AdmitDotfile::<R, ()> {
            entity,
            read_only,
            extra: (),
            marker: PhantomData,
        });
    }
}

fn accept_plan(
    requests: Query<(Entity, &PlanDotfilePackage), PendingRequestFilter<PlanDotfilePackage>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        commands.queue(AdmitDotfile::<PlanDotfilePackage, CapturedPackage> {
            entity,
            read_only: true,
            extra: CapturedPackage(request.package.clone()),
            marker: PhantomData,
        });
    }
}

fn accept_link(
    requests: Query<(Entity, &LinkDotfilePackage), PendingRequestFilter<LinkDotfilePackage>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        commands.queue(AdmitDotfile::<LinkDotfilePackage, CapturedPackage> {
            entity,
            read_only: false,
            extra: CapturedPackage(request.package.clone()),
            marker: PhantomData,
        });
    }
}

fn accept_disable(
    requests: Query<(Entity, &DisableDotfilePackage), PendingRequestFilter<DisableDotfilePackage>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        commands.queue(AdmitDotfile::<DisableDotfilePackage, CapturedPackage> {
            entity,
            read_only: false,
            extra: CapturedPackage(request.package.clone()),
            marker: PhantomData,
        });
    }
}

fn accept_unlink(
    requests: Query<(Entity, &UnlinkDotfilePackage), PendingRequestFilter<UnlinkDotfilePackage>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        commands.queue(AdmitDotfile::<UnlinkDotfilePackage, CapturedPackage> {
            entity,
            read_only: false,
            extra: CapturedPackage(request.package.clone()),
            marker: PhantomData,
        });
    }
}

fn accept_adopt(
    requests: Query<(Entity, &AdoptDotfile), PendingRequestFilter<AdoptDotfile>>,
    mut commands: Commands,
) {
    for (entity, request) in &requests {
        commands.queue(
            AdmitDotfile::<AdoptDotfile, (CapturedAdoptPath, CapturedPackage)> {
                entity,
                read_only: false,
                extra: (
                    CapturedAdoptPath(request.path.clone()),
                    CapturedPackage(request.package.clone()),
                ),
                marker: PhantomData,
            },
        );
    }
}

fn cancel_unit<R: Component>(
    work: Query<ActiveWorkData, With<CapturedKind<R>>>,
    requests: Query<&R>,
    mut commands: Commands,
) {
    for (entity, original, (), store, state, saving, rolling_back, failed) in &work {
        if !matches!(state, OperationState::Pending | OperationState::Running)
            || rolling_back
            || failed
        {
            continue;
        }
        commands.queue(CancelDotfile {
            entity,
            requester: original.requester,
            expected_store: original.store,
            store: store.clone(),
            request_matches: requests.contains(original.requester),
            saving,
        });
    }
}

fn cancel_plan(
    work: Query<ActiveWorkData<&'static CapturedPackage>, With<CapturedKind<PlanDotfilePackage>>>,
    requests: Query<&PlanDotfilePackage>,
    mut commands: Commands,
) {
    for (entity, original, captured, store, state, saving, rolling_back, failed) in &work {
        if !matches!(state, OperationState::Pending | OperationState::Running)
            || rolling_back
            || failed
        {
            continue;
        }
        commands.queue(CancelDotfile {
            entity,
            requester: original.requester,
            expected_store: original.store,
            store: store.clone(),
            request_matches: requests
                .get(original.requester)
                .is_ok_and(|r| r.package == captured.0),
            saving,
        });
    }
}

fn cancel_link(
    work: Query<ActiveWorkData<&'static CapturedPackage>, With<CapturedKind<LinkDotfilePackage>>>,
    requests: Query<&LinkDotfilePackage>,
    mut commands: Commands,
) {
    for (entity, original, captured, store, state, saving, rolling_back, failed) in &work {
        if !matches!(state, OperationState::Pending | OperationState::Running)
            || rolling_back
            || failed
        {
            continue;
        }
        commands.queue(CancelDotfile {
            entity,
            requester: original.requester,
            expected_store: original.store,
            store: store.clone(),
            request_matches: requests
                .get(original.requester)
                .is_ok_and(|r| r.package == captured.0),
            saving,
        });
    }
}

fn cancel_disable(
    work: Query<
        ActiveWorkData<&'static CapturedPackage>,
        With<CapturedKind<DisableDotfilePackage>>,
    >,
    requests: Query<&DisableDotfilePackage>,
    mut commands: Commands,
) {
    for (entity, original, captured, store, state, saving, rolling_back, failed) in &work {
        if !matches!(state, OperationState::Pending | OperationState::Running)
            || rolling_back
            || failed
        {
            continue;
        }
        commands.queue(CancelDotfile {
            entity,
            requester: original.requester,
            expected_store: original.store,
            store: store.clone(),
            request_matches: requests
                .get(original.requester)
                .is_ok_and(|r| r.package == captured.0),
            saving,
        });
    }
}

fn cancel_unlink(
    work: Query<ActiveWorkData<&'static CapturedPackage>, With<CapturedKind<UnlinkDotfilePackage>>>,
    requests: Query<&UnlinkDotfilePackage>,
    mut commands: Commands,
) {
    for (entity, original, captured, store, state, saving, rolling_back, failed) in &work {
        if !matches!(state, OperationState::Pending | OperationState::Running)
            || rolling_back
            || failed
        {
            continue;
        }
        commands.queue(CancelDotfile {
            entity,
            requester: original.requester,
            expected_store: original.store,
            store: store.clone(),
            request_matches: requests
                .get(original.requester)
                .is_ok_and(|r| r.package == captured.0),
            saving,
        });
    }
}

fn cancel_adopt(
    work: Query<
        ActiveWorkData<(&'static CapturedAdoptPath, &'static CapturedPackage)>,
        With<CapturedKind<AdoptDotfile>>,
    >,
    requests: Query<&AdoptDotfile>,
    mut commands: Commands,
) {
    for (entity, original, (path, package), store, state, saving, rolling_back, failed) in &work {
        if !matches!(state, OperationState::Pending | OperationState::Running)
            || rolling_back
            || failed
        {
            continue;
        }
        commands.queue(CancelDotfile {
            entity,
            requester: original.requester,
            expected_store: original.store,
            store: store.clone(),
            request_matches: requests
                .get(original.requester)
                .is_ok_and(|r| r.path == path.0 && r.package == package.0),
            saving,
        });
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
            store.execution.bind_waker(wake.0.clone());
        }
        let lease = match captured_lease {
            Some(lease) if store.execution.owns_lease(&lease._lease) => lease.clone(),
            Some(_) => {
                commands.entity(entity).insert(Failure(
                    "dotfile shared lease does not match the store".into(),
                ));
                continue;
            }
            None => {
                let Some(lease) = store.execution.lease() else {
                    continue;
                };
                StoreLease { _lease: lease }
            }
        };
        commands.entity(entity).insert((
            Loading,
            lease,
            ReadSpec { retain_lease: true },
            OperationState::Running,
        ));
        if let Ok(mut requester) = commands.get_entity(original.requester) {
            requester.insert(OperationState::Running);
        }
    }
}

fn loaded(
    work: Query<(Entity, &OperationState, &ReadOutcome), With<Loading>>,
    mut commands: Commands,
) {
    for (entity, state, result) in &work {
        commands.entity(entity).remove::<(Loading, ReadOutcome)>();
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
