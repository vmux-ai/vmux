#[cfg(feature = "ecs")]
use core::ffi::c_void;
#[cfg(feature = "ecs")]
use std::io;
#[cfg(feature = "ecs")]
use std::ptr;
#[cfg(feature = "ecs")]
use std::slice;

#[cfg(feature = "ecs")]
use bevy_app::{App, Plugin, Update};
#[cfg(feature = "ecs")]
use bevy_ecs::prelude::*;
#[cfg(feature = "ecs")]
use vmux_ecs::AsyncIoTask;
#[cfg(feature = "ecs")]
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
const CRED_TYPE_GENERIC: u32 = 1;
#[cfg(feature = "ecs")]
const CRED_PERSIST_LOCAL_MACHINE: u32 = 2;
#[cfg(feature = "ecs")]
const ERROR_ACCESS_DENIED: i32 = 5;
#[cfg(feature = "ecs")]
const ERROR_NOT_FOUND: i32 = 1168;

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
#[repr(C)]
struct FileTime {
    dw_low_date_time: u32,
    dw_high_date_time: u32,
}

#[cfg(feature = "ecs")]
#[repr(C)]
struct CredentialW {
    flags: u32,
    kind: u32,
    target_name: *mut u16,
    comment: *mut u16,
    last_written: FileTime,
    credential_blob_size: u32,
    credential_blob: *mut u8,
    persist: u32,
    attribute_count: u32,
    attributes: *mut c_void,
    target_alias: *mut u16,
    user_name: *mut u16,
}

#[cfg(feature = "ecs")]
#[link(name = "advapi32")]
unsafe extern "system" {
    fn CredReadW(
        target_name: *const u16,
        kind: u32,
        flags: u32,
        credential: *mut *mut CredentialW,
    ) -> i32;

    fn CredWriteW(credential: *const CredentialW, flags: u32) -> i32;

    fn CredDeleteW(target_name: *const u16, kind: u32, flags: u32) -> i32;

    fn CredFree(buffer: *mut c_void);
}

#[cfg(feature = "ecs")]
struct CredHandle(*mut CredentialW);

#[cfg(feature = "ecs")]
impl Drop for CredHandle {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                CredFree(self.0.cast());
            }
        }
    }
}

#[cfg(feature = "ecs")]
struct WideNullString(Vec<u16>);

#[cfg(feature = "ecs")]
impl TryFrom<&str> for WideNullString {
    type Error = SecretError;

    fn try_from(value: &str) -> Result<Self, Self::Error> {
        if value.contains('\0') {
            return Err(SecretError::InvalidKey);
        }
        let mut units: Vec<u16> = value.encode_utf16().collect();
        units.push(0);
        Ok(Self(units))
    }
}

#[cfg(feature = "ecs")]
struct Win32Error(io::Error);

#[cfg(feature = "ecs")]
impl From<Win32Error> for SecretError {
    fn from(Win32Error(error): Win32Error) -> Self {
        if error.raw_os_error() == Some(ERROR_ACCESS_DENIED) {
            Self::AccessDenied
        } else {
            Self::Platform(error.to_string())
        }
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
            let combined = format!("{}/{}", service.0, task_key.account);
            let mut target = WideNullString::try_from(combined.as_str())?;
            let mut user = WideNullString::try_from(task_key.account.as_str())?;
            let bytes: &[u8] = value.as_ref();
            let blob_len = u32::try_from(bytes.len())
                .map_err(|_| SecretError::Platform("secret exceeds u32 length".to_string()))?;
            let mut payload = Zeroizing::new(bytes.to_vec());
            let credential = CredentialW {
                flags: 0,
                kind: CRED_TYPE_GENERIC,
                target_name: target.0.as_mut_ptr(),
                comment: ptr::null_mut(),
                last_written: FileTime {
                    dw_low_date_time: 0,
                    dw_high_date_time: 0,
                },
                credential_blob_size: blob_len,
                credential_blob: payload.as_mut_ptr(),
                persist: CRED_PERSIST_LOCAL_MACHINE,
                attribute_count: 0,
                attributes: ptr::null_mut(),
                target_alias: ptr::null_mut(),
                user_name: user.0.as_mut_ptr(),
            };
            let ok = unsafe { CredWriteW(&credential, 0) };
            if ok == 0 {
                return Err(SecretError::from(Win32Error(io::Error::last_os_error())));
            }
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
            let combined = format!("{}/{}", service.0, task_key.account);
            let target = WideNullString::try_from(combined.as_str())?;
            let mut raw_ptr: *mut CredentialW = ptr::null_mut();
            let ok = unsafe { CredReadW(target.0.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw_ptr) };
            if ok == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() == Some(ERROR_NOT_FOUND) {
                    return Ok(KeychainTaskOutput {
                        kind: OutcomeKind::Loaded,
                        value: None,
                    });
                }
                return Err(SecretError::from(Win32Error(error)));
            }
            let handle = CredHandle(raw_ptr);
            if handle.0.is_null() {
                return Ok(KeychainTaskOutput {
                    kind: OutcomeKind::Loaded,
                    value: None,
                });
            }
            let credential = unsafe { &*handle.0 };
            let value =
                if credential.credential_blob.is_null() || credential.credential_blob_size == 0 {
                    Some(Value::default())
                } else {
                    let bytes = unsafe {
                        slice::from_raw_parts(
                            credential.credential_blob,
                            credential.credential_blob_size as usize,
                        )
                    };
                    Some(Value::try_from(bytes.to_vec())?)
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
            let combined = format!("{}/{}", service.0, task_key.account);
            let target = WideNullString::try_from(combined.as_str())?;
            let ok = unsafe { CredDeleteW(target.0.as_ptr(), CRED_TYPE_GENERIC, 0) };
            if ok == 0 {
                let error = io::Error::last_os_error();
                if error.raw_os_error() != Some(ERROR_NOT_FOUND) {
                    return Err(SecretError::from(Win32Error(error)));
                }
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
