use std::io::{self, ErrorKind, Write};
use std::process::{Command, Stdio};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::IoTask;
use zeroize::Zeroizing;

use super::ScopedService;
use crate::SecretSet;
use crate::model::{
    Backend, BackendKind, DeleteRequest, GetRequest, Key, KeychainTaskOutput, Operation,
    OperationKind, OutcomeKind, SecretError, SetRequest, Value,
};

const UNAVAILABLE_NEEDLES: &[&str] = &[
    "cannot autolaunch d-bus",
    "dbus-launch",
    "serviceunknown",
    "was not provided by any .service",
    "could not connect",
    "connection refused",
    "failed to connect to bus",
];

const DENIED_NEEDLES: &[&str] = &[
    "locked",
    "dismissed",
    "cancelled",
    "canceled",
    "denied",
    "unauthorized",
    "not authorized",
];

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

struct LinuxSpawnError(io::Error);

impl From<LinuxSpawnError> for SecretError {
    fn from(LinuxSpawnError(error): LinuxSpawnError) -> Self {
        if error.kind() == ErrorKind::NotFound {
            Self::BackendUnavailable
        } else if error.kind() == ErrorKind::PermissionDenied {
            Self::AccessDenied
        } else {
            Self::Platform(error.to_string())
        }
    }
}

struct LinuxToolFailure(String, Option<i32>);

impl From<LinuxToolFailure> for SecretError {
    fn from(LinuxToolFailure(stderr, code): LinuxToolFailure) -> Self {
        let trimmed = stderr.trim();
        let lower = trimmed.to_ascii_lowercase();
        if DENIED_NEEDLES.iter().any(|needle| lower.contains(needle)) {
            return Self::AccessDenied;
        }
        if UNAVAILABLE_NEEDLES
            .iter()
            .any(|needle| lower.contains(needle))
        {
            return Self::BackendUnavailable;
        }
        if trimmed.is_empty() {
            Self::Platform(format!("secret-tool exited with status {code:?}"))
        } else {
            Self::Platform(trimmed.to_string())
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
            let label = format!("{} ({})", service.0, task_key.account);
            let mut child = Command::new("secret-tool")
                .args([
                    "store",
                    "--label",
                    &label,
                    "service",
                    &service.0,
                    "account",
                    &task_key.account,
                ])
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|error| SecretError::from(LinuxSpawnError(error)))?;
            let Some(mut stdin) = child.stdin.take() else {
                return Err(SecretError::Platform(
                    "failed to open secret-tool stdin".to_string(),
                ));
            };
            stdin
                .write_all(value.as_ref())
                .map_err(|error| SecretError::Platform(error.to_string()))?;
            drop(stdin);
            let output = child
                .wait_with_output()
                .map_err(|error| SecretError::Platform(error.to_string()))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
                return Err(SecretError::from(LinuxToolFailure(
                    stderr,
                    output.status.code(),
                )));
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
            let output = Command::new("secret-tool")
                .args([
                    "lookup",
                    "service",
                    &service.0,
                    "account",
                    &task_key.account,
                ])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .output()
                .map_err(|error| SecretError::from(LinuxSpawnError(error)))?;
            let stdout = Zeroizing::new(output.stdout);
            if output.status.success() {
                let mut raw = stdout.to_vec();
                if raw.last() == Some(&b'\n') {
                    raw.pop();
                }
                if raw.last() == Some(&b'\r') {
                    raw.pop();
                }
                let value = Some(Value::try_from(raw)?);
                return Ok(KeychainTaskOutput {
                    kind: OutcomeKind::Loaded,
                    value,
                });
            }
            let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
            if output.status.code() == Some(1) && stderr.trim().is_empty() {
                return Ok(KeychainTaskOutput {
                    kind: OutcomeKind::Loaded,
                    value: None,
                });
            }
            Err(SecretError::from(LinuxToolFailure(
                stderr,
                output.status.code(),
            )))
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
            let output = Command::new("secret-tool")
                .args(["clear", "service", &service.0, "account", &task_key.account])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::piped())
                .output()
                .map_err(|error| SecretError::from(LinuxSpawnError(error)))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
                return Err(SecretError::from(LinuxToolFailure(
                    stderr,
                    output.status.code(),
                )));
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
