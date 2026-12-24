use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_ecs::record::{Graph, RestoreRequest, Restored, StoreOwner};
use vmux_ecs::{Operation, OperationCompleted, ProfileId, Ready};

use super::{
    Error, Fresh, Load, Loading, Observed, ReadCompleted, ReadGeneration, ReadRequest,
    RetryRequest, Root, Selection,
};
use crate::account::Set;
use crate::mutations::{EnsureDirectory, Writing};
use crate::profile::Failure;

pub(super) struct LoadingPlugin;

impl bevy_app::Plugin for LoadingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                retry.run_if(on_message::<RetryRequest>),
                load.run_if(any_with_component::<Root>),
                receive
                    .run_if(on_message::<ReadCompleted>)
                    .run_if(any_with_component::<Load>),
            )
                .chain()
                .in_set(Set::Receive),
        )
        .add_systems(
            Update,
            seed.in_set(Set::Seed).run_if(any_with_component::<Fresh>),
        );
    }
}

fn retry(mut requests: MessageReader<RetryRequest>, failed: FailedRoots, mut commands: Commands) {
    for RetryRequest(root) in requests.read() {
        if failed.contains(*root) {
            commands
                .entity(*root)
                .remove::<Error>()
                .remove::<Ready>()
                .remove::<Loading>();
        }
    }
}

fn load(roots: UnloadedRoots, mut requests: MessageWriter<ReadRequest>, mut commands: Commands) {
    for root in &roots {
        let entity = commands
            .spawn((
                Operation::bundle("account.load").unwrap(),
                Load,
                ChildOf(root),
            ))
            .id();
        commands.entity(root).insert(Loading);
        requests.write(ReadRequest { entity, root });
    }
}

fn receive(
    mut results: MessageMutator<ReadCompleted>,
    active: Query<&ChildOf, With<Load>>,
    roots: Query<(), With<Root>>,
    mut commands: Commands,
) {
    for result in results.read() {
        let Some(value) = result.result.take() else {
            continue;
        };
        let Ok(parent) = active.get(result.entity) else {
            continue;
        };
        let root = parent.parent();
        if !roots.contains(root) {
            continue;
        }
        let loaded = match value {
            Ok(loaded) => loaded,
            Err(error) => {
                commands
                    .entity(root)
                    .insert(Error(Failure::storage(error.clone())))
                    .remove::<Loading>();
                commands.trigger(OperationCompleted {
                    entity: result.entity,
                    result: Err(error),
                });
                continue;
            }
        };
        if loaded.generation > 0 && loaded.records.is_empty() {
            commands
                .entity(root)
                .insert(Error(Failure::invalid_store()))
                .remove::<Loading>();
            commands.entity(result.entity).despawn();
            continue;
        }
        for directory in loaded.directories {
            let mut observation =
                commands.spawn((Observed, ProfileId(directory.id), ChildOf(result.entity)));
            if let Some(name) = directory.name {
                observation.insert(Name::new(name));
            }
        }
        commands
            .entity(result.entity)
            .insert(ReadGeneration(loaded.generation));
        if loaded.records.is_empty() {
            commands.entity(result.entity).insert(Fresh);
        } else {
            commands
                .entity(result.entity)
                .insert(RestoreRequest(Graph(loaded.records)));
        }
    }
}

fn seed(
    pending: Seeds,
    observations: Query<(&ChildOf, &ProfileId, Option<&Name>), With<Observed>>,
    selections: Query<&Selection, With<Root>>,
    mut commands: Commands,
) {
    for (operation, parent) in &pending {
        let Ok(selection) = selections.get(parent.parent()) else {
            continue;
        };
        let scope = Uuid::new_v4();
        let account = commands
            .spawn((
                crate::profile::AccountBundle::from(scope),
                StoreOwner(operation),
            ))
            .id();
        let mut entities = vec![account];
        let mut selected = false;
        for (owner, directory, name) in &observations {
            if owner.parent() != operation {
                continue;
            }
            let label = name
                .and_then(|name| crate::profile::ProfileName(name.as_str()).validate().ok())
                .unwrap_or_else(|| crate::profile::ProfileName(&directory.0).label());
            selected |= directory.0 == selection.0;
            entities.push(
                commands
                    .spawn(crate::profile::ProfileBundle::from((
                        scope,
                        Uuid::new_v4(),
                        directory.0.as_str(),
                        label.as_str(),
                        account,
                    )))
                    .id(),
            );
        }
        if !selected {
            let label = crate::profile::ProfileName(&selection.0).label();
            entities.push(
                commands
                    .spawn(crate::profile::ProfileBundle::from((
                        scope,
                        Uuid::new_v4(),
                        selection.0.as_str(),
                        label.as_str(),
                        account,
                    )))
                    .id(),
            );
            commands
                .entity(operation)
                .insert(EnsureDirectory(selection.0.clone()));
        }
        commands.entity(operation).insert(Restored(Ok(entities)));
    }
}

type FailedRoots<'w, 's> = Query<'w, 's, (), (With<Root>, With<Error>, Without<Writing>)>;

type UnloadedRoots<'w, 's> =
    Query<'w, 's, Entity, (With<Root>, Without<Ready>, Without<Loading>, Without<Error>)>;

type Seeds<'w, 's> = Query<
    'w,
    's,
    (Entity, &'static ChildOf),
    (
        With<Fresh>,
        With<Load>,
        Without<RestoreRequest>,
        Without<Restored>,
    ),
>;
