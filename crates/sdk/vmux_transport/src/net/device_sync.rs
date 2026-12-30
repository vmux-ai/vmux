use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Startup, Update};
use bevy_ecs::prelude::{
    Changed, ChildOf, Commands, Component, Entity, IntoScheduleConfigs, Message, MessageReader,
    MessageWriter, Query, Resource, With,
};
use serde::{Deserialize, Serialize};

use super::NetSet;
use super::model::{
    CandidatePath, NodeDeviceId, Peer, PeerListSynced, PeerPublicKey, PeerRevokeRequested,
    SyncedCandidateDescriptor, SyncedPeerDescriptor,
};
use crate::DeviceId;

#[derive(Resource, Default)]
struct DeviceSyncInstalled;

#[derive(Component, Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct DeviceSyncState {
    pub last_sequence: u64,
}

#[derive(Component, Clone, Debug, Eq, PartialEq)]
pub struct TrustedDevice {
    pub device_id: String,
    pub public_key: [u8; 32],
    pub key_epoch: u32,
    pub revoked: bool,
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
pub struct SyncedDeviceDescriptor {
    pub device_id: String,
    pub public_key: [u8; 32],
    pub key_epoch: u32,
    pub revoked: bool,
}

impl From<SyncedDeviceDescriptor> for TrustedDevice {
    fn from(descriptor: SyncedDeviceDescriptor) -> Self {
        Self {
            device_id: descriptor.device_id,
            public_key: descriptor.public_key,
            key_epoch: descriptor.key_epoch,
            revoked: descriptor.revoked,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum DeviceSyncRejection {
    StaleSequence,
    RevokedSigner,
    UnknownSigner,
    KeyEpochDowngrade,
    UnknownDevice,
    RevokedDevice,
    DuplicateDeviceId,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct DeviceListApplyRequest {
    pub sequence: u64,
    pub signer_device_id: String,
    pub devices: Vec<SyncedDeviceDescriptor>,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct DeviceKeyRotateRequest {
    pub device_id: String,
    pub new_public_key: [u8; 32],
    pub new_epoch: u32,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct DeviceListApplied {
    pub sequence: u64,
    pub trusted_count: usize,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct DeviceKeyRotated {
    pub device_id: String,
    pub new_epoch: u32,
}

#[derive(Message, Clone, Debug, Eq, PartialEq)]
pub struct DeviceSyncRejected {
    pub sequence: u64,
    pub reason: DeviceSyncRejection,
}

pub struct DeviceSyncPlugin;

impl Plugin for DeviceSyncPlugin {
    fn is_unique(&self) -> bool {
        false
    }

    fn build(&self, app: &mut App) {
        if app.world().contains_resource::<DeviceSyncInstalled>() {
            return;
        }
        app.init_resource::<DeviceSyncInstalled>()
            .add_message::<DeviceListApplyRequest>()
            .add_message::<DeviceKeyRotateRequest>()
            .add_message::<DeviceListApplied>()
            .add_message::<DeviceKeyRotated>()
            .add_message::<DeviceSyncRejected>()
            .add_message::<PeerListSynced>()
            .add_message::<PeerRevokeRequested>()
            .add_systems(Startup, ensure_sync_state)
            .add_systems(
                Update,
                (apply_device_lists, rotate_device_keys, sync_trusted_peers)
                    .chain()
                    .before(NetSet::Reconcile),
            );
    }
}

fn ensure_sync_state(states: Query<&DeviceSyncState>, mut commands: Commands) {
    if states.is_empty() {
        commands.spawn(DeviceSyncState::default());
    }
}

fn apply_device_lists(
    mut requests: MessageReader<DeviceListApplyRequest>,
    mut sync_states: Query<&mut DeviceSyncState>,
    mut trusted: Query<(Entity, &mut TrustedDevice)>,
    mut applied: MessageWriter<DeviceListApplied>,
    mut rejected: MessageWriter<DeviceSyncRejected>,
    mut commands: Commands,
) {
    let incoming: Vec<DeviceListApplyRequest> = requests.read().cloned().collect();
    if incoming.is_empty() {
        return;
    }
    let Some(mut state) = sync_states.iter_mut().next() else {
        return;
    };
    let mut by_id: HashMap<String, (Entity, TrustedDevice)> = trusted
        .iter()
        .map(|(entity, device)| (device.device_id.clone(), (entity, device.clone())))
        .collect();
    for request in incoming {
        let mut rejection = if request.sequence <= state.last_sequence {
            Some(DeviceSyncRejection::StaleSequence)
        } else if request.signer_device_id.is_empty() {
            Some(DeviceSyncRejection::UnknownSigner)
        } else if by_id
            .get(&request.signer_device_id)
            .is_some_and(|(_, signer)| signer.revoked)
        {
            Some(DeviceSyncRejection::RevokedSigner)
        } else {
            None
        };
        if rejection.is_none() {
            let mut seen = HashSet::new();
            for device in &request.devices {
                if !seen.insert(device.device_id.as_str()) {
                    rejection = Some(DeviceSyncRejection::DuplicateDeviceId);
                    break;
                }
                if device.device_id == request.signer_device_id
                    && device.revoked
                    && !by_id.contains_key(&request.signer_device_id)
                {
                    rejection = Some(DeviceSyncRejection::RevokedSigner);
                    break;
                }
                if let Some((_, current)) = by_id.get(&device.device_id) {
                    if current.revoked && !device.revoked {
                        rejection = Some(DeviceSyncRejection::RevokedDevice);
                        break;
                    }
                    if device.key_epoch < current.key_epoch
                        || (device.key_epoch == current.key_epoch
                            && device.public_key != current.public_key)
                    {
                        rejection = Some(DeviceSyncRejection::KeyEpochDowngrade);
                        break;
                    }
                }
            }
        }
        if let Some(reason) = rejection {
            rejected.write(DeviceSyncRejected {
                sequence: request.sequence,
                reason,
            });
            continue;
        }
        state.last_sequence = request.sequence;
        for descriptor in request.devices {
            let device = TrustedDevice::from(descriptor);
            if let Some((entity, current)) = by_id.get_mut(&device.device_id) {
                *current = device.clone();
                if let Ok((_, mut stored)) = trusted.get_mut(*entity) {
                    *stored = device;
                } else {
                    commands.entity(*entity).insert(device);
                }
            } else {
                let entity = commands.spawn(device.clone()).id();
                by_id.insert(device.device_id.clone(), (entity, device));
            }
        }
        let trusted_count = by_id.values().filter(|(_, d)| !d.revoked).count();
        applied.write(DeviceListApplied {
            sequence: request.sequence,
            trusted_count,
        });
    }
}

fn rotate_device_keys(
    mut requests: MessageReader<DeviceKeyRotateRequest>,
    sync_states: Query<&DeviceSyncState>,
    mut trusted: Query<&mut TrustedDevice>,
    mut rotated: MessageWriter<DeviceKeyRotated>,
    mut rejected: MessageWriter<DeviceSyncRejected>,
) {
    let incoming: Vec<DeviceKeyRotateRequest> = requests.read().cloned().collect();
    if incoming.is_empty() {
        return;
    }
    let sequence = sync_states.iter().next().map_or(0, |s| s.last_sequence);
    for request in incoming {
        let Some(mut device) = trusted
            .iter_mut()
            .find(|device| device.device_id == request.device_id)
        else {
            rejected.write(DeviceSyncRejected {
                sequence,
                reason: DeviceSyncRejection::UnknownDevice,
            });
            continue;
        };
        if device.revoked {
            rejected.write(DeviceSyncRejected {
                sequence,
                reason: DeviceSyncRejection::RevokedDevice,
            });
            continue;
        }
        if request.new_epoch <= device.key_epoch {
            rejected.write(DeviceSyncRejected {
                sequence,
                reason: DeviceSyncRejection::KeyEpochDowngrade,
            });
            continue;
        }
        device.public_key = request.new_public_key;
        device.key_epoch = request.new_epoch;
        rotated.write(DeviceKeyRotated {
            device_id: request.device_id,
            new_epoch: request.new_epoch,
        });
    }
}

fn sync_trusted_peers(
    changed_devices: Query<&TrustedDevice, Changed<TrustedDevice>>,
    peers: Query<(Entity, &NodeDeviceId), With<Peer>>,
    candidates: Query<(&ChildOf, &CandidatePath)>,
    mut peer_list_synced: MessageWriter<PeerListSynced>,
    mut peer_revoke: MessageWriter<PeerRevokeRequested>,
) {
    let mut synced_peers = Vec::new();
    let peer_entities: HashMap<DeviceId, Entity> = peers
        .iter()
        .map(|(entity, id)| (id.0.clone(), entity))
        .collect();
    for device in &changed_devices {
        let device_id = DeviceId::from(device.device_id.as_str());
        let existing_candidates = peer_entities
            .get(&device_id)
            .map(|&peer_entity| {
                candidates
                    .iter()
                    .filter(|(child_of, _)| child_of.parent() == peer_entity)
                    .map(|(_, cand)| SyncedCandidateDescriptor {
                        kind: cand.kind,
                        endpoint: cand.endpoint.clone(),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if device.revoked {
            peer_revoke.write(PeerRevokeRequested {
                device_id: device_id.clone(),
            });
        }
        synced_peers.push(SyncedPeerDescriptor {
            device_id,
            public_key: PeerPublicKey::from(device.public_key).0,
            candidates: existing_candidates,
            revoked: device.revoked,
        });
    }
    if !synced_peers.is_empty() {
        peer_list_synced.write(PeerListSynced {
            peers: synced_peers,
        });
    }
}
