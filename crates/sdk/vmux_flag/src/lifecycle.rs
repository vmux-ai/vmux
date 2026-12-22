use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use crate::FlagSet;
use crate::model::{FlagIndex, FlagLocalOverrides, FlagSource, FlagState};
use crate::requests::{
    ApplyFlagSnapshotRequest, ClearLocalFlagOverrideRequest, RegisterFlagRequest,
    SetLocalFlagOverrideRequest,
};
use crate::rules::FlagCloudSnapshot;

pub(crate) struct FlagLifecyclePlugin;

impl Plugin for FlagLifecyclePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                register,
                apply_local_overrides,
                clear_local_overrides,
                apply_snapshot,
            )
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
    mut local: ResMut<FlagLocalOverrides>,
) {
    for request in requests.read() {
        local.0.insert(request.key.0.clone(), request.value.clone());
    }
}

fn clear_local_overrides(
    mut requests: MessageReader<ClearLocalFlagOverrideRequest>,
    mut local: ResMut<FlagLocalOverrides>,
) {
    for request in requests.read() {
        local.0.remove(&request.key.0);
    }
}

fn apply_snapshot(
    mut requests: MessageReader<ApplyFlagSnapshotRequest>,
    mut snapshot: ResMut<FlagCloudSnapshot>,
) {
    for request in requests.read() {
        *snapshot = request.snapshot.clone();
    }
}
