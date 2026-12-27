use std::path::PathBuf;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CapabilityId(pub String);

impl From<String> for CapabilityId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for CapabilityId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum WindowPattern {
    Exact(String),
    Prefix(String),
    Any,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OriginPattern {
    Exact(String),
    Scheme(String),
    Localhost,
    Any,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct FsScope {
    #[serde(default)]
    pub allow_roots: Vec<PathBuf>,
    #[serde(default)]
    pub deny_roots: Vec<PathBuf>,
    #[serde(default)]
    pub read: bool,
    #[serde(default)]
    pub write: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct IpcScope {
    #[serde(default)]
    pub allow_events: Vec<String>,
    #[serde(default)]
    pub deny_events: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShellScope {
    #[serde(default)]
    pub allow_open_schemes: Vec<String>,
    #[serde(default)]
    pub allow_reveal: bool,
    #[serde(default)]
    pub allow_trash: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NetworkScope {
    #[serde(default)]
    pub allow_origins: Vec<OriginPattern>,
    #[serde(default)]
    pub deny_origins: Vec<OriginPattern>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct CapabilityGrant {
    pub id: CapabilityId,
    #[serde(default)]
    pub windows: Vec<WindowPattern>,
    #[serde(default)]
    pub origins: Vec<OriginPattern>,
    #[serde(default)]
    pub ipc: IpcScope,
    #[serde(default)]
    pub fs: FsScope,
    #[serde(default)]
    pub shell: ShellScope,
    #[serde(default)]
    pub network: NetworkScope,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct SubjectContext {
    pub window: String,
    pub origin: String,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AclDecision {
    Allowed { matched_grant: CapabilityId },
    Denied { reason: DenialReason },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DenialReason {
    NoMatchingGrant,
    ExplicitlyDenied,
    PathTraversalRejected,
    InvalidPath,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RegisterCapabilityRequest {
    pub grant: CapabilityGrant,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct RevokeCapabilityRequest {
    pub id: CapabilityId,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CheckIpcAccess {
    pub correlation_id: u64,
    pub subject: SubjectContext,
    pub event_id: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CheckFsReadAccess {
    pub correlation_id: u64,
    pub subject: SubjectContext,
    pub path: PathBuf,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CheckFsWriteAccess {
    pub correlation_id: u64,
    pub subject: SubjectContext,
    pub path: PathBuf,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CheckShellOpenAccess {
    pub correlation_id: u64,
    pub subject: SubjectContext,
    pub scheme: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CheckShellRevealAccess {
    pub correlation_id: u64,
    pub subject: SubjectContext,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CheckShellTrashAccess {
    pub correlation_id: u64,
    pub subject: SubjectContext,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct CheckNetworkAccess {
    pub correlation_id: u64,
    pub subject: SubjectContext,
    pub origin: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AclEvaluated {
    pub correlation_id: u64,
    pub subject: SubjectContext,
    pub target: String,
    pub decision: AclDecision,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct AclAuditEvent {
    pub subject: SubjectContext,
    pub resource: String,
    pub decision: AclDecision,
}
