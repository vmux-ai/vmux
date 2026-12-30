#[cfg(feature = "ecs")]
use std::mem;

#[cfg(feature = "ecs")]
use bevy_app::{App, Plugin, Update};
#[cfg(feature = "ecs")]
use bevy_ecs::prelude::*;
use security_framework::base::Error as SecurityError;
use security_framework::item::{ItemClass, ItemSearchOptions, SearchResult};
#[cfg(feature = "ecs")]
use security_framework::passwords::delete_generic_password_options;
use security_framework::passwords::{
    PasswordOptions, generic_password, set_generic_password_options,
};
use security_framework_sys::base::{errSecAuthFailed, errSecItemNotFound};
#[cfg(feature = "ecs")]
use vmux_ecs::AsyncIoTask;
use zeroize::Zeroizing;

#[cfg(feature = "ecs")]
use super::ScopedService;
use super::{KeychainBytes, KeychainExists, KeychainStored};
#[cfg(feature = "ecs")]
use crate::SecretSet;
use crate::model::SecretError;
#[cfg(feature = "ecs")]
use crate::model::{
    Backend, BackendKind, DeleteRequest, GetRequest, Key, KeychainTaskOutput, Operation,
    OperationKind, OutcomeKind, SetRequest, Value,
};

const ERR_SEC_USER_CANCELED: i32 = -128;
const ERR_SEC_NOT_AVAILABLE: i32 = -25291;
const ERR_SEC_NO_SUCH_KEYCHAIN: i32 = -25294;
const ERR_SEC_INTERACTION_NOT_ALLOWED: i32 = -25308;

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

impl TryFrom<(&str, &str, Option<&str>, bool)> for KeychainBytes {
    type Error = SecretError;

    fn try_from(
        (service, account, label, silent): (&str, &str, Option<&str>, bool),
    ) -> Result<Self, Self::Error> {
        if silent {
            let mut search = ItemSearchOptions::new();
            let results = search
                .class(ItemClass::generic_password())
                .service(service)
                .account(account)
                .load_data(true)
                .skip_authenticated_items(true)
                .search();
            let Ok(results) = results else {
                return Ok(Self(None));
            };
            let bytes = results.into_iter().find_map(|result| match result {
                SearchResult::Data(payload) => Some(Zeroizing::new(payload)),
                _ => None,
            });
            return Ok(Self(bytes));
        }
        let mut options = PasswordOptions::new_generic_password(service, account);
        options.set_access_synchronized(Some(false));
        if let Some(label) = label {
            options.set_label(label);
        }
        match generic_password(options) {
            Ok(payload) => Ok(Self(Some(Zeroizing::new(payload)))),
            Err(error) if error.code() == errSecItemNotFound => Ok(Self(None)),
            Err(error) => Err(SecretError::from(MacosSecurityError(error))),
        }
    }
}

impl TryFrom<(&str, &str, Option<&str>, &[u8])> for KeychainStored {
    type Error = SecretError;

    fn try_from(
        (service, account, label, payload): (&str, &str, Option<&str>, &[u8]),
    ) -> Result<Self, Self::Error> {
        let mut options = PasswordOptions::new_generic_password(service, account);
        options.set_access_synchronized(Some(false));
        if let Some(label) = label {
            options.set_label(label);
        }
        set_generic_password_options(payload, options)
            .map_err(|error| SecretError::from(MacosSecurityError(error)))?;
        Ok(Self)
    }
}

impl From<(&str, &str)> for KeychainExists {
    fn from((service, account): (&str, &str)) -> Self {
        let mut search = ItemSearchOptions::new();
        let exists = match search
            .class(ItemClass::generic_password())
            .service(service)
            .account(account)
            .load_attributes(true)
            .search()
        {
            Ok(results) => !results.is_empty(),
            Err(error) => error.code() != errSecItemNotFound,
        };
        Self(exists)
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
        let namespace = backend.namespace.clone();
        let task_key = key.clone();
        let value = request.value.clone();
        let task = AsyncIoTask::<KeychainTaskOutput, SecretError>::spawn(async move {
            let service = ScopedService::from((namespace.as_str(), task_key.service.as_str()));
            let _ = KeychainStored::try_from((
                service.0.as_str(),
                task_key.account.as_str(),
                None,
                value.as_ref(),
            ))?;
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
        let namespace = backend.namespace.clone();
        let task_key = key.clone();
        let task = AsyncIoTask::<KeychainTaskOutput, SecretError>::spawn(async move {
            let service = ScopedService::from((namespace.as_str(), task_key.service.as_str()));
            let loaded = KeychainBytes::try_from((
                service.0.as_str(),
                task_key.account.as_str(),
                None,
                false,
            ))?;
            let value = match loaded.0 {
                Some(mut bytes) => Some(Value::try_from(mem::take(&mut *bytes))?),
                None => None,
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
        let namespace = backend.namespace.clone();
        let task_key = key.clone();
        let task = AsyncIoTask::<KeychainTaskOutput, SecretError>::spawn(async move {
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
