#[cfg(feature = "ecs")]
use std::collections::BTreeMap;
use std::fmt;

#[cfg(feature = "ecs")]
use bevy_ecs::prelude::*;
use thiserror::Error;
use zeroize::Zeroize;

#[derive(Clone, Default, Eq)]
pub struct Value(String);

impl Drop for Value {
    fn drop(&mut self) {
        self.0.zeroize();
    }
}

impl fmt::Debug for Value {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Value([REDACTED])")
    }
}

impl PartialEq for Value {
    fn eq(&self, other: &Self) -> bool {
        let left = self.0.as_bytes();
        let right = other.0.as_bytes();
        if left.len() != right.len() {
            return false;
        }
        let mut diff = 0_u8;
        for (a, b) in left.iter().zip(right.iter()) {
            diff |= a ^ b;
        }
        diff == 0
    }
}

impl AsRef<str> for Value {
    fn as_ref(&self) -> &str {
        self.0.as_str()
    }
}

impl AsRef<[u8]> for Value {
    fn as_ref(&self) -> &[u8] {
        self.0.as_bytes()
    }
}

impl From<String> for Value {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for Value {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl TryFrom<Vec<u8>> for Value {
    type Error = SecretError;

    fn try_from(bytes: Vec<u8>) -> Result<Self, Self::Error> {
        match String::from_utf8(bytes) {
            Ok(text) => Ok(Self(text)),
            Err(error) => {
                let mut invalid = error.into_bytes();
                invalid.zeroize();
                Err(SecretError::Platform(
                    "stored secret is not valid UTF-8".to_string(),
                ))
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Key {
    pub service: String,
    pub account: String,
}

impl TryFrom<(String, String)> for Key {
    type Error = SecretError;

    fn try_from((service, account): (String, String)) -> Result<Self, Self::Error> {
        let service = service.trim().to_string();
        let account = account.trim().to_string();
        if service.is_empty()
            || account.is_empty()
            || service.contains(['\0', '\r', '\n'])
            || account.contains(['\0', '\r', '\n'])
        {
            return Err(SecretError::InvalidKey);
        }
        Ok(Self { service, account })
    }
}

impl TryFrom<(&str, &str)> for Key {
    type Error = SecretError;

    fn try_from((service, account): (&str, &str)) -> Result<Self, Self::Error> {
        Self::try_from((service.to_string(), account.to_string()))
    }
}

impl TryFrom<&Key> for Key {
    type Error = SecretError;

    fn try_from(key: &Key) -> Result<Self, Self::Error> {
        Self::try_from((key.service.clone(), key.account.clone()))
    }
}

#[cfg(feature = "ecs")]
impl TryFrom<(&Backend, &Key)> for Key {
    type Error = SecretError;

    fn try_from((backend, raw_key): (&Backend, &Key)) -> Result<Self, Self::Error> {
        let key = Self::try_from(raw_key)?;
        if backend.kind == BackendKind::OsKeychain && backend.namespace.contains(['\0', '\r', '\n'])
        {
            return Err(SecretError::InvalidKey);
        }
        Ok(key)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Error)]
pub enum SecretError {
    #[error("secret key requires non-empty service and account without control characters")]
    InvalidKey,
    #[error("secret backend is unavailable")]
    BackendUnavailable,
    #[error("access to secret store was denied")]
    AccessDenied,
    #[error("secret platform error: {0}")]
    Platform(String),
}

#[cfg(feature = "ecs")]
#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct DefaultStore;

#[cfg(feature = "ecs")]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BackendKind {
    #[default]
    OsKeychain,
    Memory,
}

#[cfg(feature = "ecs")]
#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[require(MemoryEntries)]
pub struct Backend {
    pub kind: BackendKind,
    pub namespace: String,
}

#[cfg(feature = "ecs")]
impl Default for Backend {
    fn default() -> Self {
        Self {
            kind: BackendKind::OsKeychain,
            namespace: "vmux".to_string(),
        }
    }
}

#[cfg(feature = "ecs")]
impl From<BackendKind> for Backend {
    fn from(kind: BackendKind) -> Self {
        match kind {
            BackendKind::OsKeychain => Self::default(),
            BackendKind::Memory => Self {
                kind: BackendKind::Memory,
                namespace: String::new(),
            },
        }
    }
}

#[cfg(feature = "ecs")]
#[derive(Component, Clone, Debug, Default, PartialEq, Eq)]
pub struct MemoryEntries(pub BTreeMap<(String, String), Value>);

#[cfg(feature = "ecs")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OperationKind {
    Set,
    Get,
    Delete,
}

#[cfg(feature = "ecs")]
#[derive(Component, Clone, Debug, PartialEq, Eq)]
pub struct Operation {
    pub store: Entity,
    pub key: Key,
    pub kind: OperationKind,
}

#[cfg(feature = "ecs")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum OutcomeKind {
    Stored,
    Loaded,
    Deleted,
    Failed,
}

#[cfg(feature = "ecs")]
#[derive(Component, Clone, Debug, PartialEq, Eq)]
#[component(storage = "SparseSet")]
pub struct Outcome {
    pub kind: OutcomeKind,
    pub value: Option<Value>,
    pub error: Option<SecretError>,
}

#[cfg(feature = "ecs")]
#[derive(Component, Debug)]
pub(crate) struct KeychainTaskOutput {
    pub(crate) kind: OutcomeKind,
    pub(crate) value: Option<Value>,
}

#[cfg(feature = "ecs")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct SetRequest {
    pub store: Entity,
    pub key: Key,
    pub value: Value,
}

#[cfg(feature = "ecs")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct GetRequest {
    pub store: Entity,
    pub key: Key,
}

#[cfg(feature = "ecs")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct DeleteRequest {
    pub store: Entity,
    pub key: Key,
}

#[cfg(feature = "ecs")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct Stored {
    pub store: Entity,
    pub key: Key,
}

#[cfg(feature = "ecs")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct Loaded {
    pub store: Entity,
    pub key: Key,
    pub value: Option<Value>,
}

#[cfg(feature = "ecs")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct Deleted {
    pub store: Entity,
    pub key: Key,
}

#[cfg(feature = "ecs")]
#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct Failed {
    pub store: Entity,
    pub key: Key,
    pub error: SecretError,
}
