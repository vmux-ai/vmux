use bevy_app::{App, PreUpdate, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::{JobWake, OperationState};

use super::publish::PublishPhase;
use super::queries::{Facts, ScopeRequestRow};
use super::requests::{
    Acquire, AcquirePhase, Bundle, BundlePhase, Capacity, CapacityPhase, Clear, ClearPhase,
    Compile, CompilePhase, IdentityPhase, Inheritance, Invoke, InvokePhase, ResolveIdentity, Run,
    RunPhase, Sign, SignPhase, Signature, SignaturePhase, Snapshot, SnapshotPhase, Stop, StopPhase,
    Tool, ToolPhase,
};
use super::{
    Complete, DecideStage, DecideStep, Failed, Io, IoRequest, Owner, Publish, Requested, Root,
    Sequence, Work,
};
use crate::Settings;
use crate::debug::jobs::{AcquireTarget, AcquiredLock, RunProcess};
use crate::environment::EnvVar;
use crate::execution::Failure;
use crate::repository::Checkout;

pub(super) struct LifecyclePlugin;

impl bevy_app::Plugin for LifecyclePlugin {
    fn build(&self, app: &mut App) {
        if app
            .world_mut()
            .query_filtered::<Entity, With<Inheritance>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            let inheritance = Inheritance::from(
                &app.world()
                    .resource::<crate::environment::ProcessEnvironment>()
                    .0,
            );
            app.world_mut()
                .spawn((Name::new("Debug lock inheritance"), inheritance));
        }
        app.add_observer(accept::<Capacity>)
            .add_observer(accept::<Acquire>)
            .add_observer(accept::<Tool>)
            .add_observer(accept::<crate::cargo::Run>)
            .add_observer(accept::<ResolveIdentity>)
            .add_observer(accept::<Clear>)
            .add_observer(accept::<Sign>)
            .add_observer(accept::<Bundle>)
            .add_observer(accept::<Publish>)
            .add_observer(accept::<Run>)
            .add_observer(accept::<Stop>)
            .add_observer(accept::<Compile>)
            .add_observer(accept::<Snapshot>)
            .add_observer(accept::<Invoke>)
            .add_observer(accept::<Signature>)
            .add_systems(PreUpdate, cancel)
            .add_systems(
                Update,
                (initialize, cancel).chain().in_set(DecideStage::Prepare),
            )
            .add_systems(Update, (acquire, tool).chain().in_set(DecideStep::Start))
            .add_systems(Update, wake.in_set(DecideStage::Wake));
    }
}

fn accept<T: Component + Clone>(
    request: On<Requested<T>>,
    requests: Query<(), With<Work>>,
    mut commands: Commands,
) {
    if requests.contains(request.entity) {
        return;
    }
    commands
        .entity(request.entity)
        .insert(request.request.clone());
}

fn initialize(
    requests: Query<(Entity, &super::Captured), (With<Work>, Without<Root>)>,
    mut commands: Commands,
) {
    for (entity, captured) in &requests {
        commands
            .entity(entity)
            .insert((Root(captured.root), Owner(captured.root), Sequence(0)));
    }
}

fn acquire(
    mut requests: Query<
        (
            Entity,
            &Acquire,
            &Checkout,
            &mut AcquirePhase,
            &mut Sequence,
        ),
        (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
    >,
    inheritance: Single<&Inheritance>,
    facts: Facts,
    locks: Query<(Entity, &AcquiredLock, &ChildOf)>,
    wake: Res<JobWake>,
    mut commands: Commands,
) {
    for (entity, request, checkout, mut phase, mut sequence) in &mut requests {
        let previous = *phase;
        match *phase {
            AcquirePhase::Start => {
                if request.inherit
                    && super::requests::InheritedLockMatch::from((*inheritance, checkout)).0
                {
                    commands.entity(entity).insert(Complete);
                    continue;
                }
                commands.spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    AcquireTarget {
                        root: checkout.root.clone(),
                        target: checkout.target.clone(),
                    },
                    (),
                )));
                *phase = AcquirePhase::Wait;
            }
            AcquirePhase::Wait => {
                if facts.pending(entity) {
                    continue;
                }
                for (receipt, lock, parent) in &locks {
                    if parent.parent() != entity {
                        continue;
                    }
                    commands.entity(entity).insert(crate::Lease(lock.0.clone()));
                    commands.entity(receipt).remove::<AcquiredLock>();
                    *phase = AcquirePhase::Done;
                    break;
                }
            }
            AcquirePhase::Done => {
                commands.entity(entity).insert(Complete);
            }
        }
        if *phase != previous {
            wake.0.wake_by_ref();
        }
    }
}

fn tool(
    mut requests: Query<
        (
            Entity,
            &Tool,
            &Checkout,
            &Settings,
            &mut ToolPhase,
            &mut Sequence,
        ),
        (With<Root>, Without<Io>, Without<Complete>, Without<Failed>),
    >,
    facts: Facts,
    mut commands: Commands,
    wake: Res<JobWake>,
) {
    for (entity, request, checkout, settings, mut phase, mut sequence) in &mut requests {
        let previous = *phase;
        match *phase {
            ToolPhase::Start => {
                let key = match request.program.to_str() {
                    Some("cargo") => Some("CARGO_BIN"),
                    Some("dx") => Some("DX_BIN"),
                    _ => None,
                };
                let program = match key.and_then(|key| EnvVar::from((&settings.0, key)).0) {
                    Some(program) => program.to_owned(),
                    None => request.program.clone(),
                };
                let cwd = if request.program == "dx"
                    && request
                        .arguments
                        .windows(2)
                        .any(|pair| pair[0] == "--platform" && pair[1] == "web")
                {
                    checkout.root.join("website")
                } else {
                    checkout.root.clone()
                };
                commands.spawn(IoRequest::from((
                    &mut *sequence,
                    entity,
                    None,
                    RunProcess::from((
                        &settings.0,
                        cwd.as_path(),
                        program,
                        request.arguments.clone(),
                    )),
                    (),
                )));
                *phase = ToolPhase::Done;
            }
            ToolPhase::Done => {
                if !facts.pending(entity) {
                    commands.entity(entity).insert(Complete);
                }
            }
        }
        if *phase != previous {
            wake.0.wake_by_ref();
        }
    }
}

fn cancel(
    requests: Query<(Entity, &Root, &Owner, Option<&Failed>), (With<Work>, Without<Complete>)>,
    roots: Query<&OperationState, Without<Io>>,
    owners: Query<&Failed, With<Work>>,
    scope_requests: Query<ScopeRequestRow, With<Work>>,
    mut effects: Query<(&ChildOf, &mut OperationState), With<Io>>,
    mut commands: Commands,
) {
    for (entity, root, owner, failure) in &requests {
        let parent_failure = owners.get(owner.0).ok();
        let mut cursor = entity;
        let live = crate::platform::SignalPending::from(()).0.is_none()
            && loop {
                let Ok(row) = scope_requests.get(cursor) else {
                    break false;
                };
                if row.failure.is_some() || row.owner.0 != row.parent.parent() {
                    break false;
                }
                if let Some(captured) = row.captured
                    && (captured.root != row.root.0
                        || captured.root != row.parent.parent()
                        || row
                            .attempt
                            .is_none_or(|current| current.0 != captured.attempt))
                {
                    break false;
                }
                if row.owner.0 == row.root.0 {
                    break row.captured.is_some()
                        && roots
                            .get(row.root.0)
                            .is_ok_and(|state| *state == OperationState::Running);
                }
                cursor = row.owner.0;
            };
        if live
            && roots
                .get(root.0)
                .is_ok_and(|state| *state == OperationState::Running)
            && failure.is_none()
            && parent_failure.is_none()
        {
            continue;
        }
        for (parent, mut state) in &mut effects {
            if parent.parent() == entity {
                *state = OperationState::Canceled;
            }
        }
        if failure.is_none() {
            let failure = match (parent_failure, crate::platform::SignalPending::from(()).0) {
                (Some(failure), _) => failure.clone(),
                (None, Some(signal)) => Failed(Failure::from(signal)),
                (None, None) => Failed(Failure::from("Debug request owner is no longer active")),
            };
            commands.entity(entity).insert(failure);
        }
    }
}

fn wake(
    _changes: Populated<
        Entity,
        Or<(
            Changed<CapacityPhase>,
            Changed<IdentityPhase>,
            Changed<ClearPhase>,
            Changed<SignPhase>,
            Changed<BundlePhase>,
            Changed<PublishPhase>,
            Changed<RunPhase>,
            Changed<StopPhase>,
            Changed<CompilePhase>,
            Changed<SnapshotPhase>,
            Changed<InvokePhase>,
            Changed<SignaturePhase>,
            Added<Complete>,
            Added<Failed>,
        )>,
    >,
    wake: Res<JobWake>,
) {
    wake.0.wake_by_ref();
}
