use std::collections::{HashMap, HashSet};

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::{
    ChildOf, Commands, Entity, IntoScheduleConfigs, MessageReader, MessageWriter, Query, ResMut,
    With, Without,
};

use super::NetSet;
use super::model::{
    ActivePath, CandidatePath, LocalNode, NearestRelay, NetClockMs, NetworkGeneration,
    NextSessionSeq, NodeDeviceId, PathKind, PathUpgraded, Peer, PeerConnectRequested,
    PeerPathDegraded, PeerPresence, ProbeOutcome, ProbeSampleRecorded, ProbeState, RelayRegion,
    Revoked, RttSample, SwitchCooldown,
};

pub(super) struct RoutePlugin;

impl Plugin for RoutePlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, record_probes.in_set(NetSet::Reconcile))
            .add_systems(
                Update,
                (connect_peers, failover_paths, upgrade_paths)
                    .chain()
                    .in_set(NetSet::Route),
            );
    }
}

fn record_probes(
    mut reader: MessageReader<ProbeSampleRecorded>,
    mut nodes: Query<(&NetworkGeneration, &mut NetClockMs), With<LocalNode>>,
    peers: Query<(Entity, &NodeDeviceId), (With<Peer>, Without<Revoked>)>,
    mut candidates: Query<(Entity, &ChildOf, &CandidatePath, &mut ProbeState)>,
    mut commands: Commands,
) {
    let events: Vec<ProbeSampleRecorded> = reader.read().cloned().collect();
    if events.is_empty() {
        return;
    }
    let mut generation = 0;
    let max_now = events.iter().map(|event| event.now_ms).max().unwrap_or(0);
    for (node_gen, mut clock) in &mut nodes {
        generation = node_gen.0;
        clock.0 = clock.0.max(max_now);
    }
    let peer_map: HashMap<_, Entity> = peers
        .iter()
        .map(|(entity, device_id)| (device_id.0.clone(), entity))
        .collect();
    let mut spawned: HashMap<(Entity, PathKind, String), Entity> = HashMap::new();
    for event in events {
        let Some(&peer_entity) = peer_map.get(&event.device_id) else {
            continue;
        };
        let next_state = match event.outcome {
            ProbeOutcome::Succeeded => ProbeState::Succeeded,
            ProbeOutcome::TimedOut => ProbeState::TimedOut,
            ProbeOutcome::Failed => ProbeState::Failed,
        };
        let mut matched = None;
        for (cand_entity, child_of, candidate, mut state) in &mut candidates {
            if child_of.parent() == peer_entity
                && candidate.kind == event.kind
                && candidate.endpoint == event.endpoint
            {
                *state = next_state;
                matched = Some(cand_entity);
                break;
            }
        }
        let target = if let Some(entity) = matched {
            entity
        } else if let Some(&entity) =
            spawned.get(&(peer_entity, event.kind, event.endpoint.clone()))
        {
            commands.entity(entity).insert(next_state);
            entity
        } else {
            let entity = commands
                .spawn((
                    ChildOf(peer_entity),
                    CandidatePath {
                        kind: event.kind,
                        endpoint: event.endpoint.clone(),
                    },
                    next_state,
                ))
                .id();
            spawned.insert((peer_entity, event.kind, event.endpoint), entity);
            entity
        };
        if event.outcome == ProbeOutcome::Succeeded {
            commands.entity(target).insert(RttSample {
                rtt_ms: event.rtt_ms.unwrap_or(0),
                sampled_at_ms: event.now_ms,
                generation,
            });
        } else {
            commands.entity(target).remove::<RttSample>();
        }
    }
}

fn connect_peers(
    mut reader: MessageReader<PeerConnectRequested>,
    mut seq: ResMut<NextSessionSeq>,
    mut peers: Query<
        (
            Entity,
            &NodeDeviceId,
            &mut PeerPresence,
            Option<&ActivePath>,
        ),
        (With<Peer>, Without<Revoked>),
    >,
    candidates: Query<(&ChildOf, &CandidatePath, &ProbeState)>,
    relays: Query<&RelayRegion>,
    local_nodes: Query<&NearestRelay, With<LocalNode>>,
    mut commands: Commands,
) {
    let nearest_url = local_nodes
        .iter()
        .next()
        .and_then(|nearest| nearest.0.as_ref())
        .and_then(|id| {
            relays
                .iter()
                .find(|region| region.id == *id)
                .map(|region| region.url.clone())
        });
    let mut connected_now = HashSet::new();
    for event in reader.read() {
        for (entity, device_id, mut presence, active) in &mut peers {
            if device_id.0 != event.device_id || active.is_some() || !connected_now.insert(entity) {
                continue;
            }
            let mut relay_quic: Option<(String, bool)> = None;
            let mut relay_tcp: Option<(String, bool)> = None;
            for (child_of, candidate, state) in &candidates {
                if child_of.parent() != entity {
                    continue;
                }
                let healthy = !matches!(state, ProbeState::TimedOut | ProbeState::Failed);
                match candidate.kind {
                    PathKind::RelayQuic
                        if relay_quic.as_ref().is_none_or(|(_, ok)| !ok && healthy) =>
                    {
                        relay_quic = Some((candidate.endpoint.clone(), healthy));
                    }
                    PathKind::RelayTcp443
                        if relay_tcp.as_ref().is_none_or(|(_, ok)| !ok && healthy) =>
                    {
                        relay_tcp = Some((candidate.endpoint.clone(), healthy));
                    }
                    _ => {}
                }
            }
            let (kind, endpoint, next_presence) = match (&relay_quic, &relay_tcp) {
                (Some((ep, true)), _) => (PathKind::RelayQuic, ep.clone(), PeerPresence::Relayed),
                (_, Some((ep, true))) if relay_quic.is_some() => {
                    (PathKind::RelayTcp443, ep.clone(), PeerPresence::Degraded)
                }
                _ if nearest_url.is_some() => (
                    PathKind::RelayQuic,
                    nearest_url.clone().unwrap_or_default(),
                    PeerPresence::Relayed,
                ),
                (Some((ep, _)), _) => (PathKind::RelayQuic, ep.clone(), PeerPresence::Relayed),
                (_, Some((ep, _))) => (PathKind::RelayTcp443, ep.clone(), PeerPresence::Degraded),
                (None, None) => (PathKind::RelayQuic, String::new(), PeerPresence::Connecting),
            };
            seq.0 = seq.0.saturating_add(1);
            commands.entity(entity).insert(ActivePath {
                kind,
                endpoint,
                session_id: seq.0,
            });
            *presence = next_presence;
        }
    }
}

fn failover_paths(
    local_nodes: Query<(&NetworkGeneration, &NetClockMs), With<LocalNode>>,
    mut peers: Query<
        (
            Entity,
            &NodeDeviceId,
            &mut ActivePath,
            &mut PeerPresence,
            &mut SwitchCooldown,
        ),
        (With<Peer>, Without<Revoked>, Without<LocalNode>),
    >,
    candidates: Query<(&ChildOf, &CandidatePath, &ProbeState, Option<&RttSample>)>,
    mut degraded: MessageWriter<PeerPathDegraded>,
) {
    let (generation, now_ms) = local_nodes
        .iter()
        .next()
        .map_or((0, 0), |(node_gen, clock)| (node_gen.0, clock.0));
    for (peer_entity, device_id, mut active, mut presence, mut cooldown) in &mut peers {
        let mut active_state = None;
        let mut active_sample = None;
        let mut best_direct: Option<(PathKind, u32, String)> = None;
        let mut relay_quic: Option<String> = None;
        let mut relay_tcp: Option<String> = None;
        for (child_of, cand, state, sample) in &candidates {
            if child_of.parent() != peer_entity {
                continue;
            }
            if active_state.is_none()
                && cand.kind == active.kind
                && (active.endpoint.is_empty() || cand.endpoint == active.endpoint)
            {
                active_state = Some(*state);
                active_sample = sample.copied();
            }
            match cand.kind {
                PathKind::Lan | PathKind::DirectUdp => {
                    if *state == ProbeState::Succeeded
                        && let Some(sample) = sample
                        && sample.generation == generation
                        && best_direct.as_ref().is_none_or(|(k, r, _)| {
                            cand.kind > *k || (cand.kind == *k && sample.rtt_ms < *r)
                        })
                    {
                        best_direct = Some((cand.kind, sample.rtt_ms, cand.endpoint.clone()));
                    }
                }
                PathKind::RelayQuic => {
                    if !matches!(state, ProbeState::TimedOut | ProbeState::Failed)
                        && relay_quic.is_none()
                    {
                        relay_quic = Some(cand.endpoint.clone());
                    }
                }
                PathKind::RelayTcp443 => {
                    if *state != ProbeState::Failed && relay_tcp.is_none() {
                        relay_tcp = Some(cand.endpoint.clone());
                    }
                }
            }
        }
        let stale_direct = matches!(active.kind, PathKind::Lan | PathKind::DirectUdp)
            && active_sample.is_none_or(|s| s.generation != generation);
        let unhealthy = matches!(
            active_state,
            Some(ProbeState::TimedOut | ProbeState::Failed | ProbeState::Stale)
        ) || stale_direct;
        if !unhealthy {
            continue;
        }
        let fallback = best_direct
            .map(|(kind, _, ep)| (kind, ep))
            .or_else(|| relay_quic.map(|ep| (PathKind::RelayQuic, ep)))
            .or_else(|| relay_tcp.map(|ep| (PathKind::RelayTcp443, ep)));
        let Some((target_kind, target_endpoint)) = fallback else {
            *presence = PeerPresence::Degraded;
            continue;
        };
        if target_kind == active.kind && target_endpoint == active.endpoint {
            continue;
        }
        let from = active.kind;
        active.kind = target_kind;
        active.endpoint = target_endpoint;
        *presence = match target_kind {
            PathKind::Lan | PathKind::DirectUdp => PeerPresence::Direct,
            PathKind::RelayQuic => PeerPresence::Relayed,
            PathKind::RelayTcp443 => PeerPresence::Degraded,
        };
        if active_state != Some(ProbeState::Stale) {
            cooldown.last_switch_ms = Some(now_ms);
        }
        degraded.write(PeerPathDegraded {
            device_id: device_id.0.clone(),
            from,
            to: target_kind,
        });
    }
}

fn upgrade_paths(
    local_nodes: Query<(&NetworkGeneration, &NetClockMs), With<LocalNode>>,
    mut peers: Query<
        (
            Entity,
            &NodeDeviceId,
            &mut ActivePath,
            &mut PeerPresence,
            &mut SwitchCooldown,
        ),
        (With<Peer>, Without<Revoked>, Without<LocalNode>),
    >,
    candidates: Query<(&ChildOf, &CandidatePath, &ProbeState, Option<&RttSample>)>,
    mut upgraded: MessageWriter<PathUpgraded>,
) {
    let (generation, now_ms) = local_nodes
        .iter()
        .next()
        .map_or((0, 0), |(node_gen, clock)| (node_gen.0, clock.0));
    for (peer_entity, device_id, mut active, mut presence, mut cooldown) in &mut peers {
        let mut best: Option<(PathKind, u32, String)> = None;
        for (child_of, candidate, state, sample) in &candidates {
            if child_of.parent() != peer_entity || *state != ProbeState::Succeeded {
                continue;
            }
            let Some(sample) = sample else {
                continue;
            };
            let is_direct = matches!(candidate.kind, PathKind::Lan | PathKind::DirectUdp);
            if is_direct && sample.generation != generation {
                continue;
            }
            if candidate.kind <= active.kind {
                continue;
            }
            let better = best.as_ref().is_none_or(|(kind, rtt, _)| {
                candidate.kind > *kind || (candidate.kind == *kind && sample.rtt_ms < *rtt)
            });
            if better {
                best = Some((candidate.kind, sample.rtt_ms, candidate.endpoint.clone()));
            }
        }
        let Some((target_kind, rtt_ms, target_endpoint)) = best else {
            continue;
        };
        let cooled_down = cooldown
            .last_switch_ms
            .is_none_or(|last| now_ms.saturating_sub(last) >= cooldown.window_ms);
        if !cooled_down {
            continue;
        }
        let from = active.kind;
        active.kind = target_kind;
        active.endpoint = target_endpoint;
        *presence = match target_kind {
            PathKind::Lan | PathKind::DirectUdp => PeerPresence::Direct,
            PathKind::RelayQuic => PeerPresence::Relayed,
            PathKind::RelayTcp443 => PeerPresence::Degraded,
        };
        cooldown.last_switch_ms = Some(now_ms);
        upgraded.write(PathUpgraded {
            device_id: device_id.0.clone(),
            from,
            to: target_kind,
            rtt_ms,
        });
    }
}
