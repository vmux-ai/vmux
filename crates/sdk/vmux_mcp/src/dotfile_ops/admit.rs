use std::marker::PhantomData;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::query::{QueryData, QueryFilter};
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
    ExternalToolOperation, OperationFailed, OperationFinished, Store, StoreOperation,
    ToolStoreTarget,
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

#[derive(QueryFilter)]
struct PendingRequest<R: Component> {
    _accepted: Without<Accepted<R>>,
    _finished: Without<OperationFinished>,
}

#[derive(QueryData)]
struct ActiveWork {
    entity: Entity,
    work: &'static Work,
    store: &'static Store,
    state: &'static OperationState,
    saving: Has<Saving>,
    rolling_back: Has<Rollback>,
    failed: Has<Failure>,
}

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
        let direct = entity_ref.get::<Store>().cloned();
        let retained = entity_ref.contains::<OperationRetained>();
        let shared = entity_ref
            .get::<SharedReadLease>()
            .zip(entity_ref.get::<StoreLease>())
            .map(|(shared, lease)| (shared.store.clone(), lease.clone()));
        let store = match target {
            Some(target) => world
                .get::<Store>(vmux_ecs::EntityTargetOps(target).entity())
                .cloned(),
            None => direct,
        };
        let Some(store) = store else {
            world.entity_mut(self.entity).insert((
                OperationFailed("tool store is unavailable".into()),
                OperationFinished,
            ));
            return;
        };
        if let Some((shared_store, lease)) = &shared
            && (!self.read_only
                || *shared_store != store
                || !store.execution.owns_lease(&lease._lease))
        {
            world.entity_mut(self.entity).insert((
                OperationFailed("dotfile read lease does not match the accepted request".into()),
                OperationFinished,
            ));
            return;
        }
        let paths = match NativePaths::capture(&store) {
            Ok(paths) => paths,
            Err(error) => {
                world
                    .entity_mut(self.entity)
                    .insert((OperationFailed(error), OperationFinished));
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
                StoreOperation,
                OperationRetained,
            ))
            .remove::<ExternalToolOperation>();
    }
}

struct CancelDotfile {
    entity: Entity,
    requester: Entity,
    expected_store: Option<Entity>,
    store: Store,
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
                        }) && world.get::<Store>(expected) == Some(&self.store)
                    }
                    None => {
                        source.get::<ToolStoreTarget>().is_none()
                            && source.get::<Store>() == Some(&self.store)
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
    requests: Query<Entity, (With<R>, PendingRequest<R>)>,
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
    requests: Query<(Entity, &PlanDotfilePackage), PendingRequest<PlanDotfilePackage>>,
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
    requests: Query<(Entity, &LinkDotfilePackage), PendingRequest<LinkDotfilePackage>>,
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
    requests: Query<(Entity, &DisableDotfilePackage), PendingRequest<DisableDotfilePackage>>,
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
    requests: Query<(Entity, &UnlinkDotfilePackage), PendingRequest<UnlinkDotfilePackage>>,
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
    requests: Query<(Entity, &AdoptDotfile), PendingRequest<AdoptDotfile>>,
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
    work: Query<ActiveWork, With<CapturedKind<R>>>,
    requests: Query<&R>,
    mut commands: Commands,
) {
    for item in &work {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) || item.rolling_back
            || item.failed
        {
            continue;
        }
        commands.queue(CancelDotfile {
            entity: item.entity,
            requester: item.work.requester,
            expected_store: item.work.store,
            store: item.store.clone(),
            request_matches: requests.contains(item.work.requester),
            saving: item.saving,
        });
    }
}

fn cancel_plan(
    work: Query<(ActiveWork, &CapturedPackage), With<CapturedKind<PlanDotfilePackage>>>,
    requests: Query<&PlanDotfilePackage>,
    mut commands: Commands,
) {
    for (item, captured) in &work {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) || item.rolling_back
            || item.failed
        {
            continue;
        }
        commands.queue(CancelDotfile {
            entity: item.entity,
            requester: item.work.requester,
            expected_store: item.work.store,
            store: item.store.clone(),
            request_matches: requests
                .get(item.work.requester)
                .is_ok_and(|r| r.package == captured.0),
            saving: item.saving,
        });
    }
}

fn cancel_link(
    work: Query<(ActiveWork, &CapturedPackage), With<CapturedKind<LinkDotfilePackage>>>,
    requests: Query<&LinkDotfilePackage>,
    mut commands: Commands,
) {
    for (item, captured) in &work {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) || item.rolling_back
            || item.failed
        {
            continue;
        }
        commands.queue(CancelDotfile {
            entity: item.entity,
            requester: item.work.requester,
            expected_store: item.work.store,
            store: item.store.clone(),
            request_matches: requests
                .get(item.work.requester)
                .is_ok_and(|r| r.package == captured.0),
            saving: item.saving,
        });
    }
}

fn cancel_disable(
    work: Query<(ActiveWork, &CapturedPackage), With<CapturedKind<DisableDotfilePackage>>>,
    requests: Query<&DisableDotfilePackage>,
    mut commands: Commands,
) {
    for (item, captured) in &work {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) || item.rolling_back
            || item.failed
        {
            continue;
        }
        commands.queue(CancelDotfile {
            entity: item.entity,
            requester: item.work.requester,
            expected_store: item.work.store,
            store: item.store.clone(),
            request_matches: requests
                .get(item.work.requester)
                .is_ok_and(|r| r.package == captured.0),
            saving: item.saving,
        });
    }
}

fn cancel_unlink(
    work: Query<(ActiveWork, &CapturedPackage), With<CapturedKind<UnlinkDotfilePackage>>>,
    requests: Query<&UnlinkDotfilePackage>,
    mut commands: Commands,
) {
    for (item, captured) in &work {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) || item.rolling_back
            || item.failed
        {
            continue;
        }
        commands.queue(CancelDotfile {
            entity: item.entity,
            requester: item.work.requester,
            expected_store: item.work.store,
            store: item.store.clone(),
            request_matches: requests
                .get(item.work.requester)
                .is_ok_and(|r| r.package == captured.0),
            saving: item.saving,
        });
    }
}

fn cancel_adopt(
    work: Query<
        (ActiveWork, &CapturedAdoptPath, &CapturedPackage),
        With<CapturedKind<AdoptDotfile>>,
    >,
    requests: Query<&AdoptDotfile>,
    mut commands: Commands,
) {
    for (item, path, package) in &work {
        if !matches!(
            item.state,
            OperationState::Pending | OperationState::Running
        ) || item.rolling_back
            || item.failed
        {
            continue;
        }
        commands.queue(CancelDotfile {
            entity: item.entity,
            requester: item.work.requester,
            expected_store: item.work.store,
            store: item.store.clone(),
            request_matches: requests
                .get(item.work.requester)
                .is_ok_and(|r| r.path == path.0 && r.package == package.0),
            saving: item.saving,
        });
    }
}

fn begin(
    work: Query<
        (Entity, &Work, &Store, &OperationState, Option<&StoreLease>),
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
            Ok(manifest) => commands
                .entity(entity)
                .insert((Loaded, Before(manifest.clone()))),
            Err(error) => commands.entity(entity).insert(Failure(error.clone())),
        };
    }
}
