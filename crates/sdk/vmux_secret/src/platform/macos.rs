use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use security_framework::base::Error as SecurityError;
use security_framework::passwords::{
    PasswordOptions, delete_generic_password_options, generic_password,
    set_generic_password_options,
};
use security_framework_sys::base::{errSecAuthFailed, errSecItemNotFound};
use vmux_ecs::IoTask;

use super::ScopedService;
use crate::SecretSet;
use crate::model::{
    Backend, BackendKind, DeleteRequest, GetRequest, Key, KeychainTaskOutput, Operation,
    OperationKind, OutcomeKind, SecretError, SetRequest, Value,
};

const ERR_SEC_USER_CANCELED: i32 = -128;
const ERR_SEC_NOT_AVAILABLE: i32 = -25291;
const ERR_SEC_NO_SUCH_KEYCHAIN: i32 = -25294;
const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;

pub(crate) struct PlatformSecretPlugin;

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

struct MacosSecurityError(SecurityError);

impl From<MacosSecurityError> for SecretError {
    fn from(MacosSecurityError(error): MacosSecurityError) -> Self {
        match error.code() {
            code if code == errSecAuthFailed
                || code == ERR_SEC_USER_CANCELED
                || code == ERR_SEC_INTERACTION_NOT_ALLOWED =>
            {
                Self::AccessDenied
            }
            ERR_SEC_NOT_AVAILABLE | ERR_SEC_NO_SUCH_KEYCHAIN => Self::BackendUnavailable,
            _ => Self::Platform(error.to_string()),
        }
    }
}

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
        let namespace = backend.namespace.clone();
        let task_key = key.clone();
        let value = request.value.clone();
        let task = IoTask::<KeychainTaskOutput, SecretError>::spawn(async move {
            let service = ScopedService::from((namespace.as_str(), task_key.service.as_str()));
            let mut options = PasswordOptions::new_generic_password(&service.0, &task_key.account);
            options.set_access_synchronized(Some(false));
            set_generic_password_options(value.as_ref(), options)
                .map_err(|error| SecretError::from(MacosSecurityError(error)))?;
            Ok(KeychainTaskOutput {
                kind: OutcomeKind::Stored,
                value: None,
            })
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
        let namespace = backend.namespace.clone();
        let task_key = key.clone();
        let task = IoTask::<KeychainTaskOutput, SecretError>::spawn(async move {
            let service = ScopedService::from((namespace.as_str(), task_key.service.as_str()));
            let mut options = PasswordOptions::new_generic_password(&service.0, &task_key.account);
            options.set_access_synchronized(Some(false));
            let value = match generic_password(options) {
                Ok(bytes) => Some(Value::try_from(bytes)?),
                Err(error) if error.code() == errSecItemNotFound => None,
                Err(error) => return Err(SecretError::from(MacosSecurityError(error))),
            };
            Ok(KeychainTaskOutput {
                kind: OutcomeKind::Loaded,
                value,
            })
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
        let namespace = backend.namespace.clone();
        let task_key = key.clone();
        let task = IoTask::<KeychainTaskOutput, SecretError>::spawn(async move {
            let service = ScopedService::from((namespace.as_str(), task_key.service.as_str()));
            let mut options = PasswordOptions::new_generic_password(&service.0, &task_key.account);
            options.set_access_synchronized(Some(false));
            match delete_generic_password_options(options) {
                Ok(()) => {}
                Err(error) if error.code() == errSecItemNotFound => {}
                Err(error) => return Err(SecretError::from(MacosSecurityError(error))),
            }
            Ok(KeychainTaskOutput {
                kind: OutcomeKind::Deleted,
                value: None,
            })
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
