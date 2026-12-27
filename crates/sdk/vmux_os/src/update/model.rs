use std::collections::BTreeMap;
use std::env::consts;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
    Canary,
    Custom(String),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct UpdateTarget {
    pub os: String,
    pub arch: String,
}

impl Default for UpdateTarget {
    fn default() -> Self {
        Self {
            os: consts::OS.to_string(),
            arch: consts::ARCH.to_string(),
        }
    }
}

impl fmt::Display for UpdateTarget {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}-{}", self.os, self.arch)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateArtifact {
    pub url: String,
    pub sha256: String,
    pub signature: String,
    pub size_bytes: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifest {
    pub version: String,
    #[serde(default)]
    pub channel: UpdateChannel,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub published_at: String,
    #[serde(default)]
    pub artifacts: BTreeMap<String, UpdateArtifact>,
}

impl TryFrom<&[u8]> for UpdateManifest {
    type Error = serde_json::Error;

    fn try_from(bytes: &[u8]) -> Result<Self, Self::Error> {
        serde_json::from_slice(bytes)
    }
}

impl FromStr for UpdateManifest {
    type Err = serde_json::Error;

    fn from_str(input: &str) -> Result<Self, Self::Err> {
        serde_json::from_str(input)
    }
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateConfig {
    pub current_version: String,
    pub channel: UpdateChannel,
    pub target: UpdateTarget,
    pub public_key: String,
    pub endpoint_url: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum UpdatePhase {
    #[default]
    Idle,
    Checking,
    Available,
    UpToDate,
    Downloading,
    Verified,
    ReadyToInstall,
    Failed,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailableUpdate {
    pub version: String,
    pub notes: String,
    pub artifact: UpdateArtifact,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateState {
    pub phase: UpdatePhase,
    pub available: Option<AvailableUpdate>,
    pub progress_bytes: u64,
    pub total_bytes: u64,
    pub staged_path: Option<PathBuf>,
    pub last_error: Option<String>,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CheckUpdateRequest;

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateManifestReceived {
    pub manifest: UpdateManifest,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateCheckFailed {
    pub error: String,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateAvailable {
    pub update: AvailableUpdate,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateUpToDate {
    pub current_version: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq)]
pub struct VerifyStagedArtifactRequest {
    pub payload: Vec<u8>,
    pub expected_sha256: String,
    pub signature: String,
}

#[derive(Message, Event, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateArtifactVerified {
    pub version: String,
    pub sha256: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateVerificationFailed {
    pub reason: String,
}
