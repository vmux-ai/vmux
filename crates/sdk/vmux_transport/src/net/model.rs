use std::fmt::Write;

use bevy_ecs::prelude::{Component, Message, Resource};
use serde::{Deserialize, Serialize};

use crate::DeviceId;

#[derive(Resource, Default)]
pub(super) struct NextSessionSeq(pub(super) u64);

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct LocalNode;

#[derive(Component, Clone, Debug, Default, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct NodeDeviceId(pub DeviceId);

impl From<DeviceId> for NodeDeviceId {
    fn from(value: DeviceId) -> Self {
        Self(value)
    }
}

impl From<String> for NodeDeviceId {
    fn from(value: String) -> Self {
        Self(DeviceId::from(value))
    }
}

impl From<&str> for NodeDeviceId {
    fn from(value: &str) -> Self {
        Self(DeviceId::from(value))
    }
}

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NetworkGeneration(pub u64);

#[derive(Component, Clone, Copy, Debug, Eq, PartialEq)]
pub struct SwitchCooldown {
    pub window_ms: u64,
    pub last_switch_ms: Option<u64>,
}

impl Default for SwitchCooldown {
    fn default() -> Self {
        Self {
            window_ms: 5_000,
            last_switch_ms: None,
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(transparent)]
pub struct RelayRegionId(pub String);

impl From<String> for RelayRegionId {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for RelayRegionId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

#[derive(Component, Clone, Debug, Default, Eq, PartialEq)]
pub struct NearestRelay(pub Option<RelayRegionId>);

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NetClockMs(pub u64);

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Peer;

#[derive(Component, Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct PeerPublicKey(pub String);

impl From<String> for PeerPublicKey {
    fn from(value: String) -> Self {
        Self(value)
    }
}

impl From<&str> for PeerPublicKey {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

impl From<[u8; 32]> for PeerPublicKey {
    fn from(value: [u8; 32]) -> Self {
        let mut encoded = String::with_capacity(64);
        for byte in value {
            let _ = write!(encoded, "{byte:02x}");
        }
        Self(encoded)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum PathKind {
    RelayTcp443,
    RelayQuic,
    DirectUdp,
    Lan,
}

#[derive(Component, Clone, Debug, Eq, PartialEq)]
pub struct ActivePath {
    pub kind: PathKind,
    pub endpoint: String,
    pub session_id: u64,
}

#[derive(Component, Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
pub enum PeerPresence {
    #[default]
    Unknown,
    Connecting,
    Direct,
    Relayed,
    Degraded,
    Revoked,
}

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq)]
#[component(storage = "SparseSet")]
pub struct Revoked;

#[derive(Component, Clone, Debug, Eq, PartialEq)]
pub struct CandidatePath {
    pub kind: PathKind,
    pub endpoint: String,
}

#[derive(Component, Clone, Copy, Debug, Default, Eq, Hash, PartialEq)]
#[component(storage = "SparseSet")]
pub enum ProbeState {
    #[default]
    Pending,
    Succeeded,
    TimedOut,
    Failed,
    Stale,
}

#[derive(Component, Clone, Copy, Debug, Eq, PartialEq)]
#[component(storage = "SparseSet")]
pub struct RttSample {
    pub rtt_ms: u32,
    pub sampled_at_ms: u64,
    pub generation: u64,
}

#[derive(Component, Clone, Debug, Eq, PartialEq)]
pub struct RelayRegion {
    pub id: RelayRegionId,
    pub url: String,
}

#[derive(Component, Clone, Copy, Debug, Eq, PartialEq)]
#[component(storage = "SparseSet")]
pub struct RegionRtt {
    pub rtt_ms: u32,
    pub sampled_at_ms: u64,
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum ProbeOutcome {
    Succeeded,
    TimedOut,
    Failed,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SyncedCandidateDescriptor {
    pub kind: PathKind,
    pub endpoint: String,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SyncedPeerDescriptor {
    pub device_id: DeviceId,
    pub public_key: String,
    pub candidates: Vec<SyncedCandidateDescriptor>,
    pub revoked: bool,
}

#[derive(Message, Clone, Copy, Debug, Eq, PartialEq)]
pub struct AdvanceNetClock {
    pub now_ms: u64,
}

#[derive(Message, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NetworkLinkChanged;

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct PeerListSynced {
    pub peers: Vec<SyncedPeerDescriptor>,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct PeerConnectRequested {
    pub device_id: DeviceId,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct PeerRevokeRequested {
    pub device_id: DeviceId,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct ProbeSampleRecorded {
    pub device_id: DeviceId,
    pub kind: PathKind,
    pub endpoint: String,
    pub outcome: ProbeOutcome,
    pub rtt_ms: Option<u32>,
    pub now_ms: u64,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct RelayProbeRecorded {
    pub region_id: RelayRegionId,
    pub rtt_ms: u32,
    pub now_ms: u64,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct PathUpgraded {
    pub device_id: DeviceId,
    pub from: PathKind,
    pub to: PathKind,
    pub rtt_ms: u32,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct PeerPathDegraded {
    pub device_id: DeviceId,
    pub from: PathKind,
    pub to: PathKind,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct PeerRevoked {
    pub device_id: DeviceId,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct NearestRelaySelected {
    pub region_id: RelayRegionId,
    pub rtt_ms: u32,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct ReprobeRequested {
    pub device_id: DeviceId,
    pub generation: u64,
}
