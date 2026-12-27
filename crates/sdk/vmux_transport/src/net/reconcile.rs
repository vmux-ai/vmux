use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Entity, IntoScheduleConfigs, MessageReader, MessageWriter, Query, With,
    Without,
};

use super::NetSet;
use super::model::{
    ActivePath, AdvanceNetClock, CandidatePath, LocalNode, NetClockMs, NetworkGeneration,
    NetworkLinkChanged, NodeDeviceId, PathKind, Peer, PeerListSynced, PeerPresence, PeerPublicKey,
    PeerRevokeRequested, PeerRevoked, ProbeState, ReprobeRequested, Revoked, RttSample,
    SwitchCooldown,
};

pub(super) struct ReconcilePlugin;

impl Plugin for ReconcilePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (advance_clock, invalidate_link)
                .chain()
                .in_set(NetSet::Ingest),
        )
        .add_systems(
            Update,
            (sync_peers, sync_candidates, apply_revocations)
                .chain()
                .in_set(NetSet::Reconcile),
        );
    }
}

fn advance_clock(
    mut reader: MessageReader<AdvanceNetClock>,
    mut nodes: Query<&mut NetClockMs, With<LocalNode>>,
) {
    let mut latest = None;
    for event in reader.read() {
        latest = Some(latest.map_or(event.now_ms, |current: u64| current.max(event.now_ms)));
    }
    let Some(now_ms) = latest else {
        return;
    };
    for mut clock in &mut nodes {
        clock.0 = clock.0.max(now_ms);
    }
}

fn invalidate_link(
    mut reader: MessageReader<NetworkLinkChanged>,
    mut nodes: Query<&mut NetworkGeneration, With<LocalNode>>,
    mut peers: Query<
        (Entity, &NodeDeviceId, &mut SwitchCooldown),
        (With<Peer>, Without<Revoked>, Without<LocalNode>),
    >,
    mut candidates: Query<(Entity, &ChildOf, &CandidatePath, &mut ProbeState)>,
    mut reprobes: MessageWriter<ReprobeRequested>,
    mut commands: Commands,
) {
    let changes = reader.read().count() as u64;
    if changes == 0 {
        return;
    }
    let mut generation = 0;
    for mut node_gen in &mut nodes {
        node_gen.0 = node_gen.0.saturating_add(changes);
        generation = node_gen.0;
    }
    let mut invalidated_peers = HashSet::new();
    for (entity, child_of, candidate, mut probe_state) in &mut candidates {
        if matches!(candidate.kind, PathKind::Lan | PathKind::DirectUdp) {
            *probe_state = ProbeState::Stale;
            commands.entity(entity).remove::<RttSample>();
            invalidated_peers.insert(child_of.parent());
        }
    }
    for (entity, device_id, mut cooldown) in &mut peers {
        cooldown.last_switch_ms = None;
        if invalidated_peers.contains(&entity) {
            reprobes.write(ReprobeRequested {
                device_id: device_id.0.clone(),
                generation,
            });
        }
    }
}

fn sync_peers(
    mut reader: MessageReader<PeerListSynced>,
    local_nodes: Query<&SwitchCooldown, With<LocalNode>>,
    mut peers: Query<
        (
            Entity,
            &NodeDeviceId,
            &mut PeerPublicKey,
            &mut PeerPresence,
            Option<&Revoked>,
        ),
        With<Peer>,
    >,
    mut revoked_writer: MessageWriter<PeerRevoked>,
    mut commands: Commands,
) {
    let default_window = local_nodes
        .iter()
        .next()
        .map_or(SwitchCooldown::default().window_ms, |c| c.window_ms);
    let mut peer_ids: HashMap<_, Entity> = peers
        .iter()
        .map(|(entity, id, _, _, _)| (id.0.clone(), entity))
        .collect();
    let mut revoked_now = HashSet::new();
    for event in reader.read() {
        for desc in &event.peers {
            if let Some(&entity) = peer_ids.get(&desc.device_id) {
                if let Ok((_, _, mut pk, mut presence, revoked)) = peers.get_mut(entity) {
                    pk.0 = desc.public_key.clone();
                    if desc.revoked && revoked.is_none() && revoked_now.insert(entity) {
                        commands
                            .entity(entity)
                            .insert(Revoked)
                            .remove::<ActivePath>();
                        *presence = PeerPresence::Revoked;
                        revoked_writer.write(PeerRevoked {
                            device_id: desc.device_id.clone(),
                        });
                    }
                }
            } else {
                let presence = if desc.revoked {
                    PeerPresence::Revoked
                } else {
                    PeerPresence::Unknown
                };
                let entity = commands
                    .spawn((
                        Peer,
                        NodeDeviceId(desc.device_id.clone()),
                        PeerPublicKey(desc.public_key.clone()),
                        presence,
                        SwitchCooldown {
                            window_ms: default_window,
                            last_switch_ms: None,
                        },
                    ))
                    .id();
                if desc.revoked {
                    commands.entity(entity).insert(Revoked);
                    revoked_now.insert(entity);
                    revoked_writer.write(PeerRevoked {
                        device_id: desc.device_id.clone(),
                    });
                }
                peer_ids.insert(desc.device_id.clone(), entity);
            }
        }
    }
}

fn sync_candidates(
    mut reader: MessageReader<PeerListSynced>,
    peers: Query<(Entity, &NodeDeviceId), With<Peer>>,
    candidates: Query<(Entity, &ChildOf, &CandidatePath)>,
    mut commands: Commands,
) {
    let peer_ids: HashMap<_, Entity> = peers
        .iter()
        .map(|(entity, id)| (id.0.clone(), entity))
        .collect();
    let mut peer_cands: HashMap<Entity, Vec<(Entity, PathKind, String)>> = HashMap::new();
    for (entity, child_of, cand) in &candidates {
        peer_cands.entry(child_of.parent()).or_default().push((
            entity,
            cand.kind,
            cand.endpoint.clone(),
        ));
    }
    for event in reader.read() {
        for desc in &event.peers {
            let Some(&peer_entity) = peer_ids.get(&desc.device_id) else {
                continue;
            };
            let desired: HashSet<(PathKind, &str)> = desc
                .candidates
                .iter()
                .map(|c| (c.kind, c.endpoint.as_str()))
                .collect();
            let mut present = HashSet::new();
            let mut kept = Vec::new();
            if let Some(current) = peer_cands.get(&peer_entity) {
                for (cand_entity, kind, endpoint) in current {
                    if desired.contains(&(*kind, endpoint.as_str())) {
                        present.insert((*kind, endpoint.clone()));
                        kept.push((*cand_entity, *kind, endpoint.clone()));
                    } else {
                        commands.entity(*cand_entity).despawn();
                    }
                }
            }
            for cand in &desc.candidates {
                if present.insert((cand.kind, cand.endpoint.clone())) {
                    let cand_entity = commands
                        .spawn((
                            ChildOf(peer_entity),
                            CandidatePath {
                                kind: cand.kind,
                                endpoint: cand.endpoint.clone(),
                            },
                            ProbeState::Pending,
                        ))
                        .id();
                    kept.push((cand_entity, cand.kind, cand.endpoint.clone()));
                }
            }
            peer_cands.insert(peer_entity, kept);
        }
    }
}

fn apply_revocations(
    mut reader: MessageReader<PeerRevokeRequested>,
    mut peers: Query<(Entity, &NodeDeviceId, &mut PeerPresence, Option<&Revoked>), With<Peer>>,
    mut revoked_writer: MessageWriter<PeerRevoked>,
    mut commands: Commands,
) {
    let mut revoked_now = HashSet::new();
    for event in reader.read() {
        for (entity, device_id, mut presence, revoked) in &mut peers {
            if device_id.0 != event.device_id {
                continue;
            }
            if revoked.is_none() && revoked_now.insert(entity) {
                commands
                    .entity(entity)
                    .insert(Revoked)
                    .remove::<ActivePath>();
                *presence = PeerPresence::Revoked;
                revoked_writer.write(PeerRevoked {
                    device_id: event.device_id.clone(),
                });
            }
        }
    }
}
