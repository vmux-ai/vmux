use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::FlagSet;
use crate::model::{
    FlagError, FlagType, Index, Key, LocalOverrideDirty, LocalOverrides, Source, Spec, State,
};
use crate::requests::{
    ApplyFlagSnapshotRequest, ClearLocalFlagOverrideRequest, OverrideFailed, RegisterFlagRequest,
    SetLocalFlagOverrideRequest,
};
use crate::rules::CloudSnapshot;

pub(crate) struct FlagLifecyclePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RegisterStep {
    Define,
    Apply,
}

impl Plugin for FlagLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (RegisterStep::Define, RegisterStep::Apply)
                .chain()
                .in_set(FlagSet::Register),
        )
        .add_systems(
            Update,
            (
                (register, ApplyDeferred)
                    .chain()
                    .in_set(RegisterStep::Define),
                (apply_local_overrides, clear_local_overrides, apply_snapshot)
                    .chain()
                    .in_set(RegisterStep::Apply),
            ),
        );
    }
}

fn register(
    mut requests: MessageReader<RegisterFlagRequest>,
    mut index: ResMut<Index>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let key = request.definition.key.0.clone();
        if let Some(&entity) = index.0.get(&key) {
            commands.entity(entity).insert(request.definition.clone());
            continue;
        }
        let initial_state = State {
            enabled: bool::from(&request.definition.default),
            value: request.definition.default.clone(),
            source: Source::Default,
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
    index: Res<Index>,
    definitions: Query<&Spec>,
    mut locals: Query<&mut LocalOverrides>,
    mut dirties: Query<&mut LocalOverrideDirty>,
    mut failed: MessageWriter<OverrideFailed>,
    mut commands: Commands,
) {
    let (Ok(mut local), Ok(mut dirty)) = (locals.single_mut(), dirties.single_mut()) else {
        return;
    };
    for request in requests.read() {
        if request.key.0.parse::<Key>().is_err() {
            let failure = OverrideFailed {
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
                    let failure = OverrideFailed {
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
            let failure = OverrideFailed {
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
    mut locals: Query<&mut LocalOverrides>,
    mut dirties: Query<&mut LocalOverrideDirty>,
    mut failed: MessageWriter<OverrideFailed>,
    mut commands: Commands,
) {
    let (Ok(mut local), Ok(mut dirty)) = (locals.single_mut(), dirties.single_mut()) else {
        return;
    };
    for request in requests.read() {
        if request.key.0.parse::<Key>().is_err() {
            let failure = OverrideFailed {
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
    mut snapshots: Query<&mut CloudSnapshot>,
) {
    let Ok(mut snapshot) = snapshots.single_mut() else {
        return;
    };
    for request in requests.read() {
        *snapshot = request.snapshot.clone();
    }
}
