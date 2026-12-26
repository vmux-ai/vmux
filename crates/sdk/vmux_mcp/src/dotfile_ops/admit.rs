use std::marker::PhantomData;

use bevy::ecs::system::SystemParam;
use bevy::prelude::*;
use vmux_ecs::{OperationBundle, OperationRetained, OperationState, OperationTarget};

use super::{
    Accepted, Before, CapturedAdoptPath, CapturedKind, CapturedPackage, EntryCount, Failure,
    Loaded, Loading, NativePaths, Rollback, Saving, SharedReadLease, Stage, Work,
};
use crate::dotfiles::{
    AdoptDotfile, ApplyEnabledDotfiles, DisableDotfilePackage, DiscoverDotfilePackages,
    ImportAvailableDotfiles, LinkDotfilePackage, PlanDotfilePackage, UnlinkDotfilePackage,
};
use vmux_tool::storage::{ReadOutcome, ReadRequest, StoreLease};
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

type PendingRequestData<R> = (
    Entity,
    &'static R,
    Option<&'static ToolStoreTarget>,
    Option<&'static ToolStore>,
    Option<&'static OperationState>,
    Has<OperationRetained>,
    Option<(&'static SharedReadLease, &'static StoreLease)>,
);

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

type SourceRequestData<R> = (
    Option<&'static R>,
    Option<&'static ToolStoreTarget>,
    Option<&'static ToolStore>,
    Option<&'static OperationState>,
);

type RequestRow<'a> = (
    Entity,
    Option<&'a ToolStoreTarget>,
    Option<&'a ToolStore>,
    Option<&'a OperationState>,
    bool,
    Option<(&'a SharedReadLease, &'a StoreLease)>,
);

type WorkRow<'a> = (
    Entity,
    &'a Work,
    &'a ToolStore,
    &'a OperationState,
    bool,
    bool,
    bool,
);

#[derive(SystemParam)]
struct AdmitWriter<'w, 's> {
    stores: Query<'w, 's, &'static ToolStore>,
    commands: Commands<'w, 's>,
}

impl AdmitWriter<'_, '_> {
    fn admit<R: Component>(&mut self, row: RequestRow<'_>, read_only: bool, extra: impl Bundle) {
        let (entity, target, direct, state, retained, shared) = row;
        if state.is_some_and(|state| {
            !matches!(state, OperationState::Pending | OperationState::Running)
        }) {
            return;
        }
        let source = match target {
            Some(target) => self
                .stores
                .get(vmux_ecs::EntityTargetOps(*target).entity())
                .ok(),
            None => direct,
        };
        let Some(store) = source else {
            self.commands.entity(entity).insert((
                ToolOperationFailed("tool store is unavailable".into()),
                ToolOperationFinished,
            ));
            return;
        };
        if let Some((shared, lease)) = shared
            && (!read_only || shared.store != *store || !store.execution.owns_lease(&lease._lease))
        {
            self.commands.entity(entity).insert((
                ToolOperationFailed(
                    "dotfile read lease does not match the accepted request".into(),
                ),
                ToolOperationFinished,
            ));
            return;
        }
        let paths = match NativePaths::capture(store) {
            Ok(paths) => paths,
            Err(error) => {
                self.commands
                    .entity(entity)
                    .insert((ToolOperationFailed(error), ToolOperationFinished));
                return;
            }
        };
        let mut observation = self.commands.spawn((
            Name::new("Observe dotfile operation"),
            paths,
            OperationBundle::named("tool.dotfile.observe"),
            OperationRetained,
            OperationTarget::new(entity),
            Work {
                requester: entity,
                store: target.map(|target| vmux_ecs::EntityTargetOps(*target).entity()),
                retained,
            },
            store.clone(),
            CapturedKind::<R>(PhantomData),
            EntryCount::default(),
            extra,
        ));
        if let Some((_, lease)) = shared {
            observation.insert(lease.clone());
        }
        self.commands
            .entity(entity)
            .insert((
                Accepted::<R>(PhantomData),
                ToolStoreOperation,
                OperationRetained,
            ))
            .remove::<ExternalToolOperation>();
    }
}

#[derive(SystemParam)]
struct CancelWriter<'w, 's> {
    stores: Query<'w, 's, &'static ToolStore>,
    commands: Commands<'w, 's>,
}

impl CancelWriter<'_, '_> {
    fn cancel_if_invalid<R>(
        &mut self,
        row: WorkRow<'_>,
        source: Result<
            (
                Option<&R>,
                Option<&ToolStoreTarget>,
                Option<&ToolStore>,
                Option<&OperationState>,
            ),
            bevy::ecs::query::QueryEntityError,
        >,
        matches_request: impl FnOnce(Option<&R>) -> bool,
    ) {
        let (entity, original, store, state, saving, rolling_back, failed) = row;
        if !matches!(state, OperationState::Pending | OperationState::Running) {
            return;
        }
        let valid = source.is_ok_and(|(request, target, direct, state)| {
            matches_request(request)
                && state.is_none_or(|state| {
                    matches!(state, OperationState::Pending | OperationState::Running)
                })
                && match original.store {
                    Some(source) => {
                        target.is_some_and(|target| {
                            vmux_ecs::EntityTargetOps(*target).entity() == source
                        }) && self.stores.get(source).ok() == Some(store)
                    }
                    None => target.is_none() && direct == Some(store),
                }
        });
        if !valid && !rolling_back && !failed {
            let mut work = self.commands.entity(entity);
            work.insert(Failure("dotfile operation source changed".into()));
            if !saving {
                work.insert(OperationState::Canceled);
            }
        }
    }
}

fn accept_unit<R: Component>(
    requests: Query<PendingRequestData<R>, PendingRequestFilter<R>>,
    mut admission: AdmitWriter,
) {
    let read_only =
        std::any::TypeId::of::<R>() == std::any::TypeId::of::<DiscoverDotfilePackages>();
    for (entity, _, target, direct, state, retained, shared) in &requests {
        admission.admit::<R>(
            (entity, target, direct, state, retained, shared),
            read_only,
            (),
        );
    }
}

fn accept_plan(
    requests: Query<
        PendingRequestData<PlanDotfilePackage>,
        PendingRequestFilter<PlanDotfilePackage>,
    >,
    mut admission: AdmitWriter,
) {
    for (entity, request, target, direct, state, retained, shared) in &requests {
        let extra = CapturedPackage(request.package.clone());
        admission.admit::<PlanDotfilePackage>(
            (entity, target, direct, state, retained, shared),
            true,
            extra,
        );
    }
}

fn accept_link(
    requests: Query<
        PendingRequestData<LinkDotfilePackage>,
        PendingRequestFilter<LinkDotfilePackage>,
    >,
    mut admission: AdmitWriter,
) {
    for (entity, request, target, direct, state, retained, shared) in &requests {
        let extra = CapturedPackage(request.package.clone());
        admission.admit::<LinkDotfilePackage>(
            (entity, target, direct, state, retained, shared),
            false,
            extra,
        );
    }
}

fn accept_disable(
    requests: Query<
        PendingRequestData<DisableDotfilePackage>,
        PendingRequestFilter<DisableDotfilePackage>,
    >,
    mut admission: AdmitWriter,
) {
    for (entity, request, target, direct, state, retained, shared) in &requests {
        let extra = CapturedPackage(request.package.clone());
        admission.admit::<DisableDotfilePackage>(
            (entity, target, direct, state, retained, shared),
            false,
            extra,
        );
    }
}

fn accept_unlink(
    requests: Query<
        PendingRequestData<UnlinkDotfilePackage>,
        PendingRequestFilter<UnlinkDotfilePackage>,
    >,
    mut admission: AdmitWriter,
) {
    for (entity, request, target, direct, state, retained, shared) in &requests {
        let extra = CapturedPackage(request.package.clone());
        admission.admit::<UnlinkDotfilePackage>(
            (entity, target, direct, state, retained, shared),
            false,
            extra,
        );
    }
}

fn accept_adopt(
    requests: Query<PendingRequestData<AdoptDotfile>, PendingRequestFilter<AdoptDotfile>>,
    mut admission: AdmitWriter,
) {
    for (entity, request, target, direct, state, retained, shared) in &requests {
        let extra = (
            CapturedAdoptPath(request.path.clone()),
            CapturedPackage(request.package.clone()),
        );
        admission.admit::<AdoptDotfile>(
            (entity, target, direct, state, retained, shared),
            false,
            extra,
        );
    }
}

fn cancel_unit<R: Component>(
    work: Query<ActiveWorkData, With<CapturedKind<R>>>,
    requests: Query<SourceRequestData<R>>,
    mut admission: CancelWriter,
) {
    for (entity, original, (), store, state, saving, rolling_back, failed) in &work {
        admission.cancel_if_invalid(
            (entity, original, store, state, saving, rolling_back, failed),
            requests.get(original.requester),
            |request| request.is_some(),
        );
    }
}

fn cancel_plan(
    work: Query<ActiveWorkData<&'static CapturedPackage>, With<CapturedKind<PlanDotfilePackage>>>,
    requests: Query<SourceRequestData<PlanDotfilePackage>>,
    mut admission: CancelWriter,
) {
    for (entity, original, captured, store, state, saving, rolling_back, failed) in &work {
        admission.cancel_if_invalid(
            (entity, original, store, state, saving, rolling_back, failed),
            requests.get(original.requester),
            |request| request.is_some_and(|r| r.package == captured.0),
        );
    }
}

fn cancel_link(
    work: Query<ActiveWorkData<&'static CapturedPackage>, With<CapturedKind<LinkDotfilePackage>>>,
    requests: Query<SourceRequestData<LinkDotfilePackage>>,
    mut admission: CancelWriter,
) {
    for (entity, original, captured, store, state, saving, rolling_back, failed) in &work {
        admission.cancel_if_invalid(
            (entity, original, store, state, saving, rolling_back, failed),
            requests.get(original.requester),
            |request| request.is_some_and(|r| r.package == captured.0),
        );
    }
}

fn cancel_disable(
    work: Query<
        ActiveWorkData<&'static CapturedPackage>,
        With<CapturedKind<DisableDotfilePackage>>,
    >,
    requests: Query<SourceRequestData<DisableDotfilePackage>>,
    mut admission: CancelWriter,
) {
    for (entity, original, captured, store, state, saving, rolling_back, failed) in &work {
        admission.cancel_if_invalid(
            (entity, original, store, state, saving, rolling_back, failed),
            requests.get(original.requester),
            |request| request.is_some_and(|r| r.package == captured.0),
        );
    }
}

fn cancel_unlink(
    work: Query<ActiveWorkData<&'static CapturedPackage>, With<CapturedKind<UnlinkDotfilePackage>>>,
    requests: Query<SourceRequestData<UnlinkDotfilePackage>>,
    mut admission: CancelWriter,
) {
    for (entity, original, captured, store, state, saving, rolling_back, failed) in &work {
        admission.cancel_if_invalid(
            (entity, original, store, state, saving, rolling_back, failed),
            requests.get(original.requester),
            |request| request.is_some_and(|r| r.package == captured.0),
        );
    }
}

fn cancel_adopt(
    work: Query<
        ActiveWorkData<(&'static CapturedAdoptPath, &'static CapturedPackage)>,
        With<CapturedKind<AdoptDotfile>>,
    >,
    requests: Query<SourceRequestData<AdoptDotfile>>,
    mut admission: CancelWriter,
) {
    for (entity, original, (path, package), store, state, saving, rolling_back, failed) in &work {
        admission.cancel_if_invalid(
            (entity, original, store, state, saving, rolling_back, failed),
            requests.get(original.requester),
            |request| request.is_some_and(|r| r.path == path.0 && r.package == package.0),
        );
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
            ReadRequest { retain_lease: true },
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
