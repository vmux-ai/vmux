use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemParam;
use uuid::Uuid;
use vmux_ecs::{Operation, Order, Ready, Revision, Uuid as Id};

use super::{
    CreateRequest, Creation, ExpectedBinding, ImportProfileRequest, LinkRequest, MutationCompleted,
    NoUpload, RemoteRenameRequest, RenameRequest, SyncRequest, Target,
};
use crate::account::Set;
use crate::catalog::{Catalog, Error, Root};
use crate::profile::{Account, Binding, Failure, SyncEnabled};

pub(super) struct IntakePlugin;

impl bevy_app::Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                create
                    .pipe(send_mutation_failures)
                    .run_if(on_message::<CreateRequest>),
                rename
                    .pipe(send_mutation_failures)
                    .run_if(on_message::<RenameRequest>),
                import_profile
                    .pipe(send_mutation_failures)
                    .run_if(on_message::<ImportProfileRequest>),
                remote_rename
                    .pipe(send_mutation_failures)
                    .run_if(on_message::<RemoteRenameRequest>),
                link.pipe(send_mutation_failures)
                    .run_if(on_message::<LinkRequest>),
                select_sync
                    .pipe(send_mutation_failures)
                    .run_if(on_message::<SyncRequest>),
            )
                .chain()
                .in_set(Set::Receive),
        );
    }
}

#[cfg(feature = "profile-sync")]
type LocalOperations<'w, 's> = Query<
    'w,
    's,
    (&'static Id, &'static ChildOf),
    (With<Operation>, Without<crate::sync_runtime::Outbound>),
>;

#[derive(SystemParam)]
struct Queue<'w, 's> {
    roots: WritableRoots<'w, 's>,
    #[cfg(not(feature = "profile-sync"))]
    operations: Query<'w, 's, (&'static Id, &'static ChildOf), With<Operation>>,
    #[cfg(feature = "profile-sync")]
    operations: LocalOperations<'w, 's>,
}

impl Queue<'_, '_> {
    fn reserve(&mut self, root: Entity, id: Uuid) -> Result<Order, Failure> {
        if id.is_nil() {
            return Err(Failure::invalid_name());
        }
        for (operation, owner) in &self.operations {
            if owner.parent() == root && operation.0 == id.to_string() {
                return Err(Failure::conflict());
            }
        }
        let mut order = self.roots.get_mut(root).map_err(|_| Failure::not_ready())?;
        order.0 = order.0.checked_add(1).ok_or(Failure::not_ready())?;
        Ok(Order(order.0))
    }
}

fn create(
    mut requests: MessageReader<CreateRequest>,
    mut queue: Queue,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
    let mut failures = Vec::new();
    for request in requests.read() {
        let name = crate::profile::ProfileName(&request.name).validate();
        let order = queue.reserve(request.root, request.operation_id);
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
                Operation::bundle("account.create").unwrap(),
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
    mut requests: MessageReader<RenameRequest>,
    mut queue: Queue,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
    let mut failures = Vec::new();
    for request in requests.read() {
        let name = crate::profile::ProfileName(&request.name).validate();
        let order = queue.reserve(request.root, request.operation_id);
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
                Operation::bundle("account.rename").unwrap(),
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
    mut requests: MessageReader<ImportProfileRequest>,
    mut queue: Queue,
    catalog: Catalog,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
    let mut failures = Vec::new();
    for request in requests.read() {
        let id = Id(request.operation_id.to_string());
        if request.profile_id.is_nil()
            || catalog.profile(request.root, request.profile_id).is_some()
        {
            failures.push(MutationCompleted::failed(
                request.root,
                &id,
                Failure::conflict(),
                true,
            ));
            continue;
        }
        let name = crate::profile::ProfileName(&request.name).validate();
        let order = queue.reserve(request.root, request.operation_id);
        let (name, order) = match (name, order) {
            (Ok(name), Ok(order)) => (name, order),
            (Err(error), _) | (_, Err(error)) => {
                failures.push(MutationCompleted::failed(request.root, &id, error, true));
                continue;
            }
        };
        let mut entity = commands.spawn((
            Operation::bundle("account.profile-import").unwrap(),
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
    mut requests: MessageReader<RemoteRenameRequest>,
    mut queue: Queue,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
    let mut failures = Vec::new();
    for request in requests.read() {
        let id = Id(request.operation_id.to_string());
        let name = crate::profile::ProfileName(&request.name).validate();
        let order = queue.reserve(request.root, request.operation_id);
        let (name, order) = match (name, order) {
            (Ok(name), Ok(order)) => (name, order),
            (Err(error), _) | (_, Err(error)) => {
                failures.push(MutationCompleted::failed(request.root, &id, error, false));
                continue;
            }
        };
        let mut entity = commands.spawn((
            Operation::bundle("account.profile-adopt").unwrap(),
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
    mut requests: MessageReader<LinkRequest>,
    mut queue: Queue,
    catalog: Catalog,
    bindings: Query<&Binding, With<Account>>,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
    let mut failures = Vec::new();
    for request in requests.read() {
        let result = match catalog.account(request.root) {
            Some((account, id))
                if id == request.account_id
                    && crate::BindingState::from(&request.binding).valid =>
            {
                let current = bindings.get(account).ok();
                if crate::BindingState::from(&request.binding).linked
                    && current.is_some_and(|current| {
                        crate::BindingState::from(current).linked && current != &request.binding
                    })
                {
                    Err(Failure::account_mismatch())
                } else {
                    queue.reserve(request.root, request.operation_id)
                }
            }
            _ => Err(Failure::account_mismatch()),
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
                Operation::bundle("account.link").unwrap(),
                ChildOf(request.root),
                request.binding.clone(),
                order,
            ))
            .insert(Id(request.operation_id.to_string()));
    }
    failures
}

fn select_sync(
    mut requests: MessageReader<SyncRequest>,
    mut queue: Queue,
    catalog: Catalog,
    available: Query<(), With<crate::CloudAvailable>>,
    states: Query<(&Revision, Option<&Binding>), With<Account>>,
    mut commands: Commands,
) -> Vec<MutationCompleted> {
    let mut failures = Vec::new();
    for request in requests.read() {
        let result = match catalog.account(request.root) {
            Some((account, id))
                if id == request.account_id
                    && states
                        .get(account)
                        .is_ok_and(|(revision, _)| revision.0 == request.binding_revision) =>
            {
                if request.enabled && !available.contains(request.root) {
                    Err(Failure::access_denied())
                } else if request.enabled
                    && !states.get(account).is_ok_and(|(_, binding)| {
                        binding.is_some_and(|binding| crate::BindingState::from(binding).linked)
                    })
                {
                    Err(Failure::not_linked())
                } else {
                    queue.reserve(request.root, request.operation_id)
                }
            }
            _ => Err(Failure::account_mismatch()),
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
                Operation::bundle("account.sync-preference").unwrap(),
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

type WritableRoots<'w, 's> =
    Query<'w, 's, &'static mut Order, (With<Root>, With<Ready>, Without<Error>)>;
