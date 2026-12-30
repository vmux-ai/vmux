use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::{Operation, OperationBundle, Order, Ready, Revision, Uuid as Id};

use super::{
    CreateRequest, Creation, ExpectedBinding, ImportProfileRequest, LinkRequest, MutationCompleted,
    NoUpload, Proposal, RemoteRenameRequest, RenameRequest, SyncRequest, Target,
};
use crate::account::Set;
use crate::catalog::{Error, Root};
use crate::profile::{Account, Binding, Failure, FailureKind, Owner, Profile, SyncEnabled};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum IntakeStage {
    Local,
    Remote,
    Account,
}

pub(super) struct IntakePlugin;

impl bevy_app::Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                IntakeStage::Local,
                IntakeStage::Remote,
                IntakeStage::Account,
            )
                .chain()
                .in_set(Set::Receive),
        )
        .add_systems(
            Update,
            (
                create.pipe(send_mutation_failures),
                rename.pipe(send_mutation_failures),
            )
                .chain()
                .in_set(IntakeStage::Local),
        )
        .add_systems(
            Update,
            (
                import_profile.pipe(send_mutation_failures),
                remote_rename.pipe(send_mutation_failures),
            )
                .chain()
                .in_set(IntakeStage::Remote),
        )
        .add_systems(
            Update,
            (
                link.pipe(send_mutation_failures),
                select_sync.pipe(send_mutation_failures),
            )
                .chain()
                .in_set(IntakeStage::Account),
        );
    }
}

fn create(
    mut requests: PopulatedMessageReader<CreateRequest>,
    mut roots: Query<&mut Order, (With<Root>, With<Ready>, Without<Error>)>,
    #[cfg(not(feature = "profile-sync"))] operations: Query<(&Id, &ChildOf), With<Operation>>,
    #[cfg(feature = "profile-sync")] operations: Query<
        (&Id, &ChildOf),
        (With<Operation>, Without<crate::sync_runtime::Outbound>),
    >,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
    let mut failures = Vec::new();
    for request in requests.read() {
        let name = String::try_from(crate::profile::ProfileName(&request.name));
        let order = if request.operation_id.is_nil() {
            Err(Failure::from(FailureKind::InvalidName))
        } else if operations.iter().any(|(op, owner)| {
            owner.parent() == request.root && op.0 == request.operation_id.to_string()
        }) {
            Err(Failure::from(FailureKind::Conflict))
        } else {
            roots
                .get_mut(request.root)
                .map_err(|_| Failure::from(FailureKind::NotReady))
                .and_then(|mut order| {
                    order.0 = order
                        .0
                        .checked_add(1)
                        .ok_or(Failure::from(FailureKind::NotReady))?;
                    Ok(Order(order.0))
                })
        };
        let (name, order) = match (name, order) {
            (Ok(name), Ok(order)) => (name, order),
            (Err(error), _) | (_, Err(error)) => {
                failures.push(MutationCompleted {
                    root: request.root,
                    operation_id: request.operation_id,
                    result: Err(error),
                    directory_id: None,
                    created: true,
                });
                continue;
            }
        };
        commands
            .spawn((
                OperationBundle::named("account.create"),
                Creation,
                ChildOf(request.root),
                Name::new(name),
                order,
            ))
            .insert(Id(request.operation_id.to_string()));
    }
    failures
}

fn rename(
    mut requests: PopulatedMessageReader<RenameRequest>,
    mut roots: Query<&mut Order, (With<Root>, With<Ready>, Without<Error>)>,
    #[cfg(not(feature = "profile-sync"))] operations: Query<(&Id, &ChildOf), With<Operation>>,
    #[cfg(feature = "profile-sync")] operations: Query<
        (&Id, &ChildOf),
        (With<Operation>, Without<crate::sync_runtime::Outbound>),
    >,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
    let mut failures = Vec::new();
    for request in requests.read() {
        let name = String::try_from(crate::profile::ProfileName(&request.name));
        let order = if request.operation_id.is_nil() {
            Err(Failure::from(FailureKind::InvalidName))
        } else if operations.iter().any(|(op, owner)| {
            owner.parent() == request.root && op.0 == request.operation_id.to_string()
        }) {
            Err(Failure::from(FailureKind::Conflict))
        } else {
            roots
                .get_mut(request.root)
                .map_err(|_| Failure::from(FailureKind::NotReady))
                .and_then(|mut order| {
                    order.0 = order
                        .0
                        .checked_add(1)
                        .ok_or(Failure::from(FailureKind::NotReady))?;
                    Ok(Order(order.0))
                })
        };
        let (name, order) = match (name, order) {
            (Ok(name), Ok(order)) => (name, order),
            (Err(error), _) | (_, Err(error)) => {
                failures.push(MutationCompleted {
                    root: request.root,
                    operation_id: request.operation_id,
                    result: Err(error),
                    directory_id: None,
                    created: false,
                });
                continue;
            }
        };
        commands
            .spawn((
                OperationBundle::named("account.rename"),
                Target(request.profile_id),
                ChildOf(request.root),
                Name::new(name),
                order,
            ))
            .insert(Id(request.operation_id.to_string()));
    }
    failures
}

fn import_profile(
    mut requests: PopulatedMessageReader<ImportProfileRequest>,
    mut roots: Query<&mut Order, (With<Root>, With<Ready>, Without<Error>)>,
    #[cfg(not(feature = "profile-sync"))] operations: Query<(&Id, &ChildOf), With<Operation>>,
    #[cfg(feature = "profile-sync")] operations: Query<
        (&Id, &ChildOf),
        (With<Operation>, Without<crate::sync_runtime::Outbound>),
    >,
    accounts: Query<(Entity, &Id, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    profiles: Query<(&Id, &Owner), (With<Profile>, Without<Root>, Without<Proposal>)>,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
    let mut failures = Vec::new();
    for request in requests.read() {
        let id = Id(request.operation_id.to_string());
        let existing_profile = accounts
            .iter()
            .find(|(_, account_id, parent)| {
                parent.is_some_and(|p| p.parent() == request.root)
                    && account_id.0.parse::<Uuid>().is_ok()
            })
            .is_some_and(|(account, _, _)| {
                profiles.iter().any(|(pid, owner)| {
                    owner.0 == account && pid.0 == request.profile_id.to_string()
                })
            });
        if request.profile_id.is_nil() || existing_profile {
            failures.push(MutationCompleted::from((
                request.root,
                &id,
                Failure::from(FailureKind::Conflict),
                true,
            )));
            continue;
        }
        let name = String::try_from(crate::profile::ProfileName(&request.name));
        let order = if request.operation_id.is_nil() {
            Err(Failure::from(FailureKind::InvalidName))
        } else if operations
            .iter()
            .any(|(op, owner)| owner.parent() == request.root && op.0 == id.0)
        {
            Err(Failure::from(FailureKind::Conflict))
        } else {
            roots
                .get_mut(request.root)
                .map_err(|_| Failure::from(FailureKind::NotReady))
                .and_then(|mut order| {
                    order.0 = order
                        .0
                        .checked_add(1)
                        .ok_or(Failure::from(FailureKind::NotReady))?;
                    Ok(Order(order.0))
                })
        };
        let (name, order) = match (name, order) {
            (Ok(name), Ok(order)) => (name, order),
            (Err(error), _) | (_, Err(error)) => {
                failures.push(MutationCompleted::from((request.root, &id, error, true)));
                continue;
            }
        };
        let mut entity = commands.spawn((
            OperationBundle::named("account.profile-import"),
            Creation,
            NoUpload,
            Target(request.profile_id),
            Name::new(name),
            SyncEnabled(true),
            ChildOf(request.root),
            order,
        ));
        entity.insert(id);
        #[cfg(feature = "profile-sync")]
        entity.insert((request.scope.clone(), request.checkpoint.clone()));
        #[cfg(not(feature = "profile-sync"))]
        let _ = &mut entity;
    }
    failures
}

fn remote_rename(
    mut requests: PopulatedMessageReader<RemoteRenameRequest>,
    mut roots: Query<&mut Order, (With<Root>, With<Ready>, Without<Error>)>,
    #[cfg(not(feature = "profile-sync"))] operations: Query<(&Id, &ChildOf), With<Operation>>,
    #[cfg(feature = "profile-sync")] operations: Query<
        (&Id, &ChildOf),
        (With<Operation>, Without<crate::sync_runtime::Outbound>),
    >,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
    let mut failures = Vec::new();
    for request in requests.read() {
        let id = Id(request.operation_id.to_string());
        let name = String::try_from(crate::profile::ProfileName(&request.name));
        let order = if request.operation_id.is_nil() {
            Err(Failure::from(FailureKind::InvalidName))
        } else if operations
            .iter()
            .any(|(op, owner)| owner.parent() == request.root && op.0 == id.0)
        {
            Err(Failure::from(FailureKind::Conflict))
        } else {
            roots
                .get_mut(request.root)
                .map_err(|_| Failure::from(FailureKind::NotReady))
                .and_then(|mut order| {
                    order.0 = order
                        .0
                        .checked_add(1)
                        .ok_or(Failure::from(FailureKind::NotReady))?;
                    Ok(Order(order.0))
                })
        };
        let (name, order) = match (name, order) {
            (Ok(name), Ok(order)) => (name, order),
            (Err(error), _) | (_, Err(error)) => {
                failures.push(MutationCompleted::from((request.root, &id, error, false)));
                continue;
            }
        };
        let mut entity = commands.spawn((
            OperationBundle::named("account.profile-adopt"),
            NoUpload,
            Target(request.profile_id),
            Name::new(name),
            ChildOf(request.root),
            order,
        ));
        entity.insert(id);
        #[cfg(feature = "profile-sync")]
        {
            entity.insert((request.scope.clone(), request.checkpoint.clone()));
            if request.checkpoint.deleted {
                entity.insert(SyncEnabled(false));
            }
        }
        #[cfg(not(feature = "profile-sync"))]
        let _ = &mut entity;
    }
    failures
}

fn link(
    mut requests: PopulatedMessageReader<LinkRequest>,
    mut roots: Query<&mut Order, (With<Root>, With<Ready>, Without<Error>)>,
    #[cfg(not(feature = "profile-sync"))] operations: Query<(&Id, &ChildOf), With<Operation>>,
    #[cfg(feature = "profile-sync")] operations: Query<
        (&Id, &ChildOf),
        (With<Operation>, Without<crate::sync_runtime::Outbound>),
    >,
    accounts: Query<(&Id, Option<&Binding>, Option<&ChildOf>), (With<Account>, Without<Root>)>,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
    let mut failures = Vec::new();
    for request in requests.read() {
        let found = accounts
            .iter()
            .find(|(_, _, parent)| parent.is_some_and(|p| p.parent() == request.root))
            .and_then(|(id, binding, _)| Some((id.0.parse::<Uuid>().ok()?, binding)));
        let result = match found {
            Some((id, current))
                if id == request.account_id
                    && crate::BindingState::from(&request.binding).valid =>
            {
                if crate::BindingState::from(&request.binding).linked
                    && current.is_some_and(|current| {
                        crate::BindingState::from(current).linked && current != &request.binding
                    })
                {
                    Err(Failure::from(FailureKind::AccountMismatch))
                } else if request.operation_id.is_nil() {
                    Err(Failure::from(FailureKind::InvalidName))
                } else if operations.iter().any(|(op, owner)| {
                    owner.parent() == request.root && op.0 == request.operation_id.to_string()
                }) {
                    Err(Failure::from(FailureKind::Conflict))
                } else {
                    roots
                        .get_mut(request.root)
                        .map_err(|_| Failure::from(FailureKind::NotReady))
                        .and_then(|mut order| {
                            order.0 = order
                                .0
                                .checked_add(1)
                                .ok_or(Failure::from(FailureKind::NotReady))?;
                            Ok(Order(order.0))
                        })
                }
            }
            _ => Err(Failure::from(FailureKind::AccountMismatch)),
        };
        let order = match result {
            Ok(order) => order,
            Err(error) => {
                failures.push(MutationCompleted {
                    root: request.root,
                    operation_id: request.operation_id,
                    result: Err(error),
                    directory_id: None,
                    created: false,
                });
                continue;
            }
        };
        commands
            .spawn((
                OperationBundle::named("account.link"),
                ChildOf(request.root),
                request.binding.clone(),
                order,
            ))
            .insert(Id(request.operation_id.to_string()));
    }
    failures
}

fn select_sync(
    mut requests: PopulatedMessageReader<SyncRequest>,
    mut roots: Query<&mut Order, (With<Root>, With<Ready>, Without<Error>)>,
    #[cfg(not(feature = "profile-sync"))] operations: Query<(&Id, &ChildOf), With<Operation>>,
    #[cfg(feature = "profile-sync")] operations: Query<
        (&Id, &ChildOf),
        (With<Operation>, Without<crate::sync_runtime::Outbound>),
    >,
    accounts: Query<
        (&Id, &Revision, Option<&Binding>, Option<&ChildOf>),
        (With<Account>, Without<Root>),
    >,
    available: Query<(), With<crate::CloudAvailable>>,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
    let mut failures = Vec::new();
    for request in requests.read() {
        let found = accounts
            .iter()
            .find(|(_, _, _, parent)| parent.is_some_and(|p| p.parent() == request.root))
            .and_then(|(id, rev, binding, _)| Some((id.0.parse::<Uuid>().ok()?, rev.0, binding)));
        let result = match found {
            Some((id, rev, binding))
                if id == request.account_id && rev == request.binding_revision =>
            {
                if request.enabled && !available.contains(request.root) {
                    Err(Failure::from(FailureKind::AccessDenied))
                } else if request.enabled
                    && !binding.is_some_and(|b| crate::BindingState::from(b).linked)
                {
                    Err(Failure::from(FailureKind::NotLinked))
                } else if request.operation_id.is_nil() {
                    Err(Failure::from(FailureKind::InvalidName))
                } else if operations.iter().any(|(op, owner)| {
                    owner.parent() == request.root && op.0 == request.operation_id.to_string()
                }) {
                    Err(Failure::from(FailureKind::Conflict))
                } else {
                    roots
                        .get_mut(request.root)
                        .map_err(|_| Failure::from(FailureKind::NotReady))
                        .and_then(|mut order| {
                            order.0 = order
                                .0
                                .checked_add(1)
                                .ok_or(Failure::from(FailureKind::NotReady))?;
                            Ok(Order(order.0))
                        })
                }
            }
            _ => Err(Failure::from(FailureKind::AccountMismatch)),
        };
        let order = match result {
            Ok(order) => order,
            Err(error) => {
                failures.push(MutationCompleted {
                    root: request.root,
                    operation_id: request.operation_id,
                    result: Err(error),
                    directory_id: None,
                    created: false,
                });
                continue;
            }
        };
        commands
            .spawn((
                OperationBundle::named("account.sync-preference"),
                Target(request.profile_id),
                ChildOf(request.root),
                SyncEnabled(request.enabled),
                ExpectedBinding(request.binding_revision),
                order,
            ))
            .insert(Id(request.operation_id.to_string()));
    }
    failures
}

fn send_mutation_failures(
    In(failures): In<Vec<MutationCompleted>>,
    mut replies: MessageWriter<MutationCompleted>,
) {
    for failure in failures {
        replies.write(failure);
    }
}
