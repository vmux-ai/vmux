use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use uuid::Uuid;
use vmux_contract::ProfileId;
use vmux_ecs::record::{Graph, RestoreSpec, Restored, StoreOwner};
use vmux_ecs::{Loading, OperationBundle, OperationCompleted, Ready};

use super::{
    Error, Fresh, Load, Observed, ReadCompleted, ReadGeneration, ReadRequest, RetryRequest, Root,
    Selection,
};
use crate::account::Set;
use crate::mutations::{EnsureDirectory, Writing};
use crate::profile::{Failure, FailureKind};

pub(super) struct LoadingPlugin;

impl bevy_app::Plugin for LoadingPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (retry, load, receive.run_if(on_message::<ReadCompleted>))
                .chain()
                .in_set(Set::Receive),
        )
        .add_systems(Update, seed.in_set(Set::Seed));
    }
}

fn retry(
    mut requests: PopulatedMessageReader<RetryRequest>,
    failed: Query<(), (With<Root>, With<Error>, Without<Writing>)>,
    mut commands: Commands,
) {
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

fn load(
    roots: Populated<Entity, (With<Root>, Without<Ready>, Without<Loading>, Without<Error>)>,
    mut requests: MessageWriter<ReadRequest>,
    mut commands: Commands,
) {
    for root in &roots {
        let entity = commands
            .spawn((OperationBundle::named("account.load"), Load, ChildOf(root)))
            .id();
        commands.entity(root).insert(Loading);
        requests.write(ReadRequest { entity, root });
    }
}

fn receive(
    mut results: MessageMutator<ReadCompleted>,
    active: Populated<&ChildOf, With<Load>>,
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
                    .insert(Error(Failure::from((FailureKind::Storage, error.clone()))))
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
                .insert(Error(Failure::from(FailureKind::InvalidStore)))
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
                .insert(RestoreSpec(Graph(loaded.records)));
        }
    }
}

fn seed(
    pending: Populated<
        (Entity, &ChildOf),
        (
            With<Fresh>,
            With<Load>,
            Without<RestoreSpec>,
            Without<Restored>,
        ),
    >,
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
                .and_then(|name| String::try_from(crate::profile::ProfileName(name.as_str())).ok())
                .unwrap_or_else(|| {
                    Name::from(crate::profile::ProfileName(&directory.0))
                        .as_str()
                        .to_string()
                });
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
            let label = Name::from(crate::profile::ProfileName(&selection.0));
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
