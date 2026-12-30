#[cfg(feature = "ecs")]
use bevy_app::{App, Plugin, Update};
#[cfg(feature = "ecs")]
use bevy_ecs::prelude::*;
#[cfg(feature = "ecs")]
use vmux_ecs::AsyncIoTask;

use super::{KeychainBytes, KeychainExists, KeychainStored};
#[cfg(feature = "ecs")]
use crate::SecretSet;
use crate::model::SecretError;
#[cfg(feature = "ecs")]
use crate::model::{
    Backend, BackendKind, DeleteRequest, GetRequest, Key, KeychainTaskOutput, Operation,
    OperationKind, SetRequest,
};

impl TryFrom<(&str, &str, Option<&str>, bool)> for KeychainBytes {
    type Error = SecretError;

    fn try_from(
        (_service, _account, _label, _silent): (&str, &str, Option<&str>, bool),
    ) -> Result<Self, Self::Error> {
        Err(SecretError::BackendUnavailable)
    }
}

impl TryFrom<(&str, &str, Option<&str>, &[u8])> for KeychainStored {
    type Error = SecretError;

    fn try_from(
        (_service, _account, _label, _payload): (&str, &str, Option<&str>, &[u8]),
    ) -> Result<Self, Self::Error> {
        Err(SecretError::BackendUnavailable)
    }
}

impl From<(&str, &str)> for KeychainExists {
    fn from((_service, _account): (&str, &str)) -> Self {
        Self(false)
    }
}

#[cfg(feature = "ecs")]
pub(crate) struct PlatformSecretPlugin;

#[cfg(feature = "ecs")]
impl Plugin for PlatformSecretPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (admit_set, admit_get, admit_delete)
                .chain()
                .in_set(SecretSet::Admit),
        );
    }
}

#[cfg(feature = "ecs")]
fn admit_set(
    mut requests: MessageReader<SetRequest>,
    stores: Query<&Backend>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let store = request.store;
        let Ok(backend) = stores.get(store) else {
            continue;
        };
        if backend.kind != BackendKind::OsKeychain {
            continue;
        }
        let Ok(key) = Key::try_from((backend, &request.key)) else {
            continue;
        };
        let task = AsyncIoTask::<KeychainTaskOutput, SecretError>::spawn(async {
            Err(SecretError::BackendUnavailable)
        });
        commands.spawn((
            ChildOf(store),
            Operation {
                store,
                key,
                kind: OperationKind::Set,
            },
            task,
        ));
    }
}

#[cfg(feature = "ecs")]
fn admit_get(
    mut requests: MessageReader<GetRequest>,
    stores: Query<&Backend>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let store = request.store;
        let Ok(backend) = stores.get(store) else {
            continue;
        };
        if backend.kind != BackendKind::OsKeychain {
            continue;
        }
        let Ok(key) = Key::try_from((backend, &request.key)) else {
            continue;
        };
        let task = AsyncIoTask::<KeychainTaskOutput, SecretError>::spawn(async {
            Err(SecretError::BackendUnavailable)
        });
        commands.spawn((
            ChildOf(store),
            Operation {
                store,
                key,
                kind: OperationKind::Get,
            },
            task,
        ));
    }
}

#[cfg(feature = "ecs")]
fn admit_delete(
    mut requests: MessageReader<DeleteRequest>,
    stores: Query<&Backend>,
    mut commands: Commands,
) {
    for request in requests.read() {
        let store = request.store;
        let Ok(backend) = stores.get(store) else {
            continue;
        };
        if backend.kind != BackendKind::OsKeychain {
            continue;
        }
        let Ok(key) = Key::try_from((backend, &request.key)) else {
            continue;
        };
        let task = AsyncIoTask::<KeychainTaskOutput, SecretError>::spawn(async {
            Err(SecretError::BackendUnavailable)
        });
        commands.spawn((
            ChildOf(store),
            Operation {
                store,
                key,
                kind: OperationKind::Delete,
            },
            task,
        ));
    }
}
