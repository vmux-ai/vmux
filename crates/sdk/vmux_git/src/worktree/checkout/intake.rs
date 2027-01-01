use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::time::{Clock, DeadlinePlugin, DeadlineReached, Instant};
use vmux_ecs::{Cwd, Operation, OperationState, OperationTarget};

use super::{
    AbortRequested, BaseRef, BranchCreated, BranchSelected, CheckoutRetry, CleanupHold,
    Destination, Generated, IntakeSet, KeepCheckout, Phase, Progress, RequestedBranch, Restored,
    RetainedReason, RetryDeadline, RetryReady, StorageRoot,
};
use crate::worktree::WorktreeName;

pub(super) struct IntakePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum IntakePhase {
    Accept,
    Control,
    Retry,
}

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(DeadlinePlugin::<CheckoutRetry>::default())
            .add_observer(on_retry_ready)
            .add_observer(retire_target)
            .add_message::<CreateCheckout>()
            .add_message::<CreateBranchCheckout>()
            .add_message::<SelectBranchCheckout>()
            .add_message::<RestoreCheckout>()
            .add_message::<CommitCheckout>()
            .add_message::<CancelCheckout>()
            .add_message::<RetainCheckout>()
            .add_message::<HoldCheckout>()
            .add_message::<ReleaseCheckout>()
            .add_message::<CheckoutPrepared>()
            .add_message::<CheckoutFailed>()
            .configure_sets(
                Update,
                (
                    IntakePhase::Accept,
                    IntakePhase::Control,
                    IntakePhase::Retry,
                )
                    .chain()
                    .in_set(IntakeSet),
            )
            .add_systems(
                Update,
                (accept_create, accept_branch, accept_select, accept_restore)
                    .chain()
                    .in_set(IntakePhase::Accept),
            )
            .add_systems(
                Update,
                (preserve, holds, release_holds, cancel)
                    .chain()
                    .in_set(IntakePhase::Control),
            )
            .add_systems(Update, retry_lock.in_set(IntakePhase::Retry));
    }
}

#[derive(Message)]
pub struct CreateCheckout {
    pub operation: Entity,
    pub directory: PathBuf,
    pub managed_root: PathBuf,
    pub slug_hint: String,
}

#[derive(Message)]
pub struct CreateBranchCheckout {
    pub operation: Entity,
    pub directory: PathBuf,
    pub managed_root: PathBuf,
    pub branch: String,
}

#[derive(Message)]
pub struct SelectBranchCheckout {
    pub operation: Entity,
    pub directory: PathBuf,
    pub managed_root: PathBuf,
    pub branch: String,
}

#[derive(Message)]
pub struct RestoreCheckout {
    pub operation: Entity,
    pub directory: PathBuf,
    pub managed_root: PathBuf,
    pub checkout: PathBuf,
    pub branch: String,
    pub base_ref: String,
}

#[derive(Message)]
pub struct CommitCheckout {
    pub operation: Entity,
    pub target: Entity,
    pub revision: u64,
}

#[derive(Message)]
pub struct CancelCheckout {
    pub operation: Entity,
}

#[derive(Message)]
pub struct RetainCheckout {
    pub operation: Entity,
    pub reason: String,
}

#[derive(Message)]
pub struct HoldCheckout {
    pub operation: Entity,
    pub owner: Entity,
}

#[derive(Message)]
pub struct ReleaseCheckout {
    pub operation: Entity,
    pub owner: Entity,
}

#[derive(Message)]
pub struct CheckoutPrepared {
    pub operation: Entity,
}

#[derive(Message)]
pub struct CheckoutFailed {
    pub operation: Entity,
    pub error: String,
}

fn on_retry_ready(reached: On<DeadlineReached<CheckoutRetry>>, mut commands: Commands) {
    commands.entity(reached.entity).try_insert(RetryReady);
}

fn retire_target(
    removed: On<Remove<OperationTarget>>,
    operations: Query<(), With<Progress>>,
    mut commands: Commands,
) {
    let operation = removed.event_target();
    if operations.contains(operation) {
        commands.entity(operation).try_insert(AbortRequested);
    }
}

fn accept_create(
    mut requests: MessageReader<CreateCheckout>,
    eligible: Query<&OperationState, (With<Operation>, Without<Progress>)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !eligible
            .get(request.operation)
            .is_ok_and(|state| *state == OperationState::Pending)
        {
            continue;
        }
        commands.entity(request.operation).insert((
            OperationState::Running,
            Cwd(request.directory.clone()),
            StorageRoot(request.managed_root.clone()),
            WorktreeName(request.slug_hint.clone()),
            Generated,
            Progress(Phase::Input),
        ));
    }
}

fn accept_branch(
    mut requests: MessageReader<CreateBranchCheckout>,
    eligible: Query<&OperationState, (With<Operation>, Without<Progress>)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !eligible
            .get(request.operation)
            .is_ok_and(|state| *state == OperationState::Pending)
        {
            continue;
        }
        commands.entity(request.operation).insert((
            OperationState::Running,
            Cwd(request.directory.clone()),
            StorageRoot(request.managed_root.clone()),
            RequestedBranch(request.branch.trim().to_string()),
            BranchCreated,
            Progress(Phase::Input),
        ));
    }
}

fn accept_select(
    mut requests: MessageReader<SelectBranchCheckout>,
    eligible: Query<&OperationState, (With<Operation>, Without<Progress>)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !eligible
            .get(request.operation)
            .is_ok_and(|state| *state == OperationState::Pending)
        {
            continue;
        }
        commands.entity(request.operation).insert((
            OperationState::Running,
            Cwd(request.directory.clone()),
            StorageRoot(request.managed_root.clone()),
            RequestedBranch(request.branch.trim().to_string()),
            BranchSelected,
            Progress(Phase::Input),
        ));
    }
}

fn accept_restore(
    mut requests: MessageReader<RestoreCheckout>,
    eligible: Query<&OperationState, (With<Operation>, Without<Progress>)>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !eligible
            .get(request.operation)
            .is_ok_and(|state| *state == OperationState::Pending)
        {
            continue;
        }
        commands.entity(request.operation).insert((
            OperationState::Running,
            Cwd(request.directory.clone()),
            StorageRoot(request.managed_root.clone()),
            RequestedBranch(request.branch.trim().to_string()),
            BaseRef(request.base_ref.clone()),
            Destination(request.checkout.clone()),
            Restored,
            Progress(Phase::Input),
        ));
    }
}

fn preserve(
    mut requests: MessageReader<RetainCheckout>,
    operations: Query<&OperationState, With<Progress>>,
    mut commands: Commands,
) {
    for request in requests.read() {
        if !operations
            .get(request.operation)
            .is_ok_and(|state| matches!(state, OperationState::Pending | OperationState::Running))
        {
            continue;
        }
        commands.entity(request.operation).insert((
            KeepCheckout,
            RetainedReason(request.reason.clone()),
            AbortRequested,
        ));
    }
}

fn holds(
    mut requested: MessageReader<HoldCheckout>,
    operations: Query<Option<&CleanupHold>, With<Progress>>,
    owners: Query<&OperationState>,
    mut commands: Commands,
) {
    for request in requested.read() {
        if !owners
            .get(request.owner)
            .is_ok_and(|state| matches!(state, OperationState::Pending | OperationState::Running))
        {
            continue;
        }
        if operations
            .get(request.operation)
            .is_ok_and(|hold| hold.is_none_or(|hold| hold.0 == request.owner))
        {
            commands
                .entity(request.operation)
                .insert(CleanupHold(request.owner));
        }
    }
}

fn release_holds(
    mut released: MessageReader<ReleaseCheckout>,
    operations: Query<&CleanupHold, With<Progress>>,
    mut commands: Commands,
) {
    for release in released.read() {
        if operations
            .get(release.operation)
            .is_ok_and(|hold| hold.0 == release.owner)
        {
            commands.entity(release.operation).remove::<CleanupHold>();
        }
    }
}

fn cancel(mut requests: MessageReader<CancelCheckout>, mut commands: Commands) {
    for request in requests.read() {
        commands
            .entity(request.operation)
            .try_insert(AbortRequested);
    }
}

fn retry_lock(
    operations: Query<(Entity, &Progress, Option<&RetryDeadline>, Has<RetryReady>)>,
    clock: Res<Clock>,
    mut commands: Commands,
) {
    for (operation, progress, deadline, ready) in &operations {
        let next = match progress.0 {
            Phase::LockPause => Phase::Lock,
            Phase::CleanupLockPause => Phase::CleanupLock,
            Phase::CleanupReferencePause => Phase::CleanupReferences,
            _ => continue,
        };
        if !ready && !deadline.is_some_and(|deadline| Instant::from(&*clock) >= deadline.at) {
            continue;
        }
        commands
            .entity(operation)
            .insert(Progress(next))
            .remove::<(RetryDeadline, RetryReady)>();
    }
}
