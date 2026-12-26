use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::FlagSet;
use crate::model::{
    FlagDefinition, FlagError, FlagIndex, FlagLocalOverrides, FlagSource, FlagState, FlagType,
    LocalOverrideDirty,
};
use crate::requests::{
    ApplyFlagSnapshotRequest, ClearLocalFlagOverrideRequest, FlagOverrideFailed,
    RegisterFlagRequest, SetLocalFlagOverrideRequest,
};
use crate::rules::FlagCloudSnapshot;

pub(crate) struct FlagLifecyclePlugin;

impl Plugin for FlagLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                register,
                ApplyDeferred,
                apply_local_overrides,
                clear_local_overrides,
                apply_snapshot,
            )
                .chain()
                .in_set(FlagSet::Register),
        );
    }
}

fn register(
    mut requests: MessageReader<RegisterFlagRequest>,
    mut index: ResMut<FlagIndex>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let key = request.definition.key.0.clone();
        if let Some(&entity) = index.0.get(&key) {
            commands.entity(entity).insert(request.definition.clone());
            continue;
        }
        let initial_state = FlagState {
            enabled: bool::from(&request.definition.default),
            value: request.definition.default.clone(),
            source: FlagSource::Default,
            variant: None,
        };
        let entity = commands
            .spawn((request.definition.clone(), initial_state))
            .id();
        index.0.insert(key, entity);
    }
}

fn apply_local_overrides(
    mut requests: MessageReader<SetLocalFlagOverrideRequest>,
    index: Res<FlagIndex>,
    definitions: Query<&FlagDefinition>,
    mut locals: Query<&mut FlagLocalOverrides>,
    mut dirties: Query<&mut LocalOverrideDirty>,
    mut failed: MessageWriter<FlagOverrideFailed>,
    mut commands: Commands,
) {
    let (Ok(mut local), Ok(mut dirty)) = (locals.single_mut(), dirties.single_mut()) else {
        return;
    };
    for request in requests.read() {
        if !request.key.is_valid() {
            let failure = FlagOverrideFailed {
                error: FlagError::InvalidKey(request.key.0.clone()),
            };
            failed.write(failure.clone());
            commands.trigger(failure);
            continue;
        }
        if let Some(&entity) = index.0.get(&request.key.0) {
            if let Ok(definition) = definitions.get(entity) {
                let expected = FlagType::from(&definition.default);
                let actual = FlagType::from(&request.value);
                if expected != actual {
                    let failure = FlagOverrideFailed {
                        error: FlagError::TypeMismatch {
                            key: request.key.0.clone(),
                            expected,
                            actual,
                        },
                    };
                    failed.write(failure.clone());
                    commands.trigger(failure);
                    continue;
                }
            }
        } else if !index.0.is_empty() {
            let failure = FlagOverrideFailed {
                error: FlagError::UnknownFlag(request.key.0.clone()),
            };
            failed.write(failure.clone());
            commands.trigger(failure);
            continue;
        }
        if local.0.get(&request.key.0) != Some(&request.value) {
            local.0.insert(request.key.0.clone(), request.value.clone());
            dirty.0 = true;
        }
    }
}

fn clear_local_overrides(
    mut requests: MessageReader<ClearLocalFlagOverrideRequest>,
    mut locals: Query<&mut FlagLocalOverrides>,
    mut dirties: Query<&mut LocalOverrideDirty>,
    mut failed: MessageWriter<FlagOverrideFailed>,
    mut commands: Commands,
) {
    let (Ok(mut local), Ok(mut dirty)) = (locals.single_mut(), dirties.single_mut()) else {
        return;
    };
    for request in requests.read() {
        if !request.key.is_valid() {
            let failure = FlagOverrideFailed {
                error: FlagError::InvalidKey(request.key.0.clone()),
            };
            failed.write(failure.clone());
            commands.trigger(failure);
            continue;
        }
        if local.0.remove(&request.key.0).is_some() {
            dirty.0 = true;
        }
    }
}

fn apply_snapshot(
    mut requests: MessageReader<ApplyFlagSnapshotRequest>,
    mut snapshots: Query<&mut FlagCloudSnapshot>,
) {
    let Ok(mut snapshot) = snapshots.single_mut() else {
        return;
    };
    for request in requests.read() {
        *snapshot = request.snapshot.clone();
    }
}
