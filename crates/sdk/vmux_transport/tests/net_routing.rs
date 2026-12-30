#![cfg(feature = "ecs")]

use bevy_app::App;
use bevy_ecs::component::StorageType;
use bevy_ecs::prelude::{ChildOf, Entity, Message, Messages, With};
use vmux_transport::{
    ActivePath, AdvanceNetClock, CandidatePath, DeviceId, LocalNode, NearestRelay,
    NearestRelaySelected, NetClockMs, NetPlugin, NetworkGeneration, NetworkLinkChanged,
    NodeDeviceId, PathKind, PathUpgraded, Peer, PeerConnectRequested, PeerListSynced,
    PeerPathDegraded, PeerPresence, PeerRevokeRequested, PeerRevoked, ProbeOutcome,
    ProbeSampleRecorded, ProbeState, RegionRtt, RelayProbeRecorded, RelayRegion, RelayRegionId,
    ReprobeRequested, Revoked, RttSample, SwitchCooldown, SyncedCandidateDescriptor,
    SyncedPeerDescriptor,
};

fn build_app(window_ms: u64, initial_ms: u64) -> App {
    let mut app = App::new();
    app.add_plugins(NetPlugin);
    app.world_mut().spawn((
        LocalNode,
        NodeDeviceId::from("local-phone"),
        NetworkGeneration(0),
        SwitchCooldown {
            window_ms,
            last_switch_ms: None,
        },
        NearestRelay(None),
        NetClockMs(initial_ms),
    ));
    app
}

fn default_candidates() -> Vec<SyncedCandidateDescriptor> {
    vec![
        SyncedCandidateDescriptor {
            kind: PathKind::Lan,
            endpoint: "192.168.1.42:4433".to_string(),
        },
        SyncedCandidateDescriptor {
            kind: PathKind::DirectUdp,
            endpoint: "203.0.113.10:4433".to_string(),
        },
        SyncedCandidateDescriptor {
            kind: PathKind::RelayQuic,
            endpoint: "relay-us.vmux.ai:443".to_string(),
        },
        SyncedCandidateDescriptor {
            kind: PathKind::RelayTcp443,
            endpoint: "https://relay-us.vmux.ai:443".to_string(),
        },
    ]
}

fn sync_and_connect(app: &mut App, device: &str) {
    app.world_mut().write_message(PeerListSynced {
        peers: vec![SyncedPeerDescriptor {
            device_id: DeviceId::from(device),
            public_key: format!("pk-{device}"),
            candidates: default_candidates(),
            revoked: false,
        }],
    });
    app.world_mut().write_message(PeerConnectRequested {
        device_id: DeviceId::from(device),
    });
    app.update();
}

fn peer_state(app: &mut App, device: &str) -> (Entity, Option<ActivePath>, PeerPresence, bool) {
    let target = DeviceId::from(device);
    let mut query = app.world_mut().query_filtered::<(
        Entity,
        &NodeDeviceId,
        Option<&ActivePath>,
        &PeerPresence,
        Option<&Revoked>,
    ), With<Peer>>();
    query
        .iter(app.world())
        .find(|(_, id, _, _, _)| id.0 == target)
        .map(|(entity, _, active, presence, revoked)| {
            (entity, active.cloned(), *presence, revoked.is_some())
        })
        .expect("peer entity exists")
}

fn drain_messages<M: Message + Clone>(app: &mut App) -> Vec<M> {
    let mut messages = app.world_mut().resource_mut::<Messages<M>>();
    messages.drain().collect()
}

#[test]
fn lan_upgrade_preserves_session_and_emits_path_upgraded() {
    let mut app = build_app(5_000, 1_000);
    sync_and_connect(&mut app, "desk-1");

    let (_, initial_path, initial_presence, revoked) = peer_state(&mut app, "desk-1");
    let initial_path = initial_path.expect("relay-first active path");
    assert_eq!(initial_path.kind, PathKind::RelayQuic);
    assert_eq!(initial_path.endpoint, "relay-us.vmux.ai:443");
    assert_eq!(initial_presence, PeerPresence::Relayed);
    assert!(!revoked);

    app.world_mut().write_message(ProbeSampleRecorded {
        device_id: DeviceId::from("desk-1"),
        kind: PathKind::DirectUdp,
        endpoint: "203.0.113.10:4433".to_string(),
        outcome: ProbeOutcome::Succeeded,
        rtt_ms: Some(18),
        now_ms: 1_040,
    });
    app.world_mut().write_message(ProbeSampleRecorded {
        device_id: DeviceId::from("desk-1"),
        kind: PathKind::Lan,
        endpoint: "192.168.1.42:4433".to_string(),
        outcome: ProbeOutcome::Succeeded,
        rtt_ms: Some(2),
        now_ms: 1_050,
    });
    app.update();

    let (_, upgraded_path, upgraded_presence, _) = peer_state(&mut app, "desk-1");
    let upgraded_path = upgraded_path.expect("upgraded active path");
    assert_eq!(upgraded_path.kind, PathKind::Lan);
    assert_eq!(upgraded_path.endpoint, "192.168.1.42:4433");
    assert_eq!(upgraded_path.session_id, initial_path.session_id);
    assert_eq!(upgraded_presence, PeerPresence::Direct);

    let upgrades = drain_messages::<PathUpgraded>(&mut app);
    assert_eq!(
        upgrades,
        vec![PathUpgraded {
            device_id: DeviceId::from("desk-1"),
            from: PathKind::RelayQuic,
            to: PathKind::Lan,
            rtt_ms: 2,
        }]
    );
}

#[test]
fn direct_path_loss_falls_back_to_relay_without_session_drop() {
    let mut app = build_app(5_000, 1_000);
    sync_and_connect(&mut app, "desk-1");

    app.world_mut().write_message(ProbeSampleRecorded {
        device_id: DeviceId::from("desk-1"),
        kind: PathKind::Lan,
        endpoint: "192.168.1.42:4433".to_string(),
        outcome: ProbeOutcome::Succeeded,
        rtt_ms: Some(3),
        now_ms: 1_050,
    });
    app.update();

    let (_, direct_path, direct_presence, _) = peer_state(&mut app, "desk-1");
    let direct_path = direct_path.expect("direct path active");
    assert_eq!(direct_path.kind, PathKind::Lan);
    assert_eq!(direct_presence, PeerPresence::Direct);
    let _ = drain_messages::<PathUpgraded>(&mut app);

    app.world_mut().write_message(ProbeSampleRecorded {
        device_id: DeviceId::from("desk-1"),
        kind: PathKind::Lan,
        endpoint: "192.168.1.42:4433".to_string(),
        outcome: ProbeOutcome::TimedOut,
        rtt_ms: None,
        now_ms: 1_100,
    });
    app.update();

    let (_, fallback_path, fallback_presence, _) = peer_state(&mut app, "desk-1");
    let fallback_path = fallback_path.expect("relay fallback active");
    assert_eq!(fallback_path.kind, PathKind::RelayQuic);
    assert_eq!(fallback_path.endpoint, "relay-us.vmux.ai:443");
    assert_eq!(fallback_path.session_id, direct_path.session_id);
    assert_eq!(fallback_presence, PeerPresence::Relayed);

    let degradations = drain_messages::<PeerPathDegraded>(&mut app);
    assert_eq!(
        degradations,
        vec![PeerPathDegraded {
            device_id: DeviceId::from("desk-1"),
            from: PathKind::Lan,
            to: PathKind::RelayQuic,
        }]
    );
}

#[test]
fn network_link_changed_invalidates_stale_candidates_and_reprobes() {
    let mut app = build_app(5_000, 1_000);
    sync_and_connect(&mut app, "desk-1");

    app.world_mut().write_message(ProbeSampleRecorded {
        device_id: DeviceId::from("desk-1"),
        kind: PathKind::Lan,
        endpoint: "192.168.1.42:4433".to_string(),
        outcome: ProbeOutcome::Succeeded,
        rtt_ms: Some(2),
        now_ms: 1_050,
    });
    app.update();
    let (peer_entity, before_path, _, _) = peer_state(&mut app, "desk-1");
    let before_path = before_path.expect("lan path active");
    assert_eq!(before_path.kind, PathKind::Lan);
    let _ = drain_messages::<PathUpgraded>(&mut app);

    app.world_mut().write_message(NetworkLinkChanged);
    app.update();

    let generation = app
        .world_mut()
        .query_filtered::<&NetworkGeneration, With<LocalNode>>()
        .single(app.world())
        .expect("local node generation")
        .0;
    assert_eq!(generation, 1);

    let mut cand_query = app
        .world_mut()
        .query::<(&ChildOf, &CandidatePath, &ProbeState, Option<&RttSample>)>();
    for (child_of, cand, state, sample) in cand_query.iter(app.world()) {
        if child_of.parent() == peer_entity
            && matches!(cand.kind, PathKind::Lan | PathKind::DirectUdp)
        {
            assert_eq!(*state, ProbeState::Stale);
            assert!(sample.is_none());
        }
    }

    let (_, degraded_path, degraded_presence, _) = peer_state(&mut app, "desk-1");
    let degraded_path = degraded_path.expect("relay continuity path");
    assert_eq!(degraded_path.kind, PathKind::RelayQuic);
    assert_eq!(degraded_path.session_id, before_path.session_id);
    assert_eq!(degraded_presence, PeerPresence::Relayed);

    let reprobes = drain_messages::<ReprobeRequested>(&mut app);
    assert_eq!(
        reprobes,
        vec![ReprobeRequested {
            device_id: DeviceId::from("desk-1"),
            generation: 1,
        }]
    );
    let degradations = drain_messages::<PeerPathDegraded>(&mut app);
    assert_eq!(
        degradations,
        vec![PeerPathDegraded {
            device_id: DeviceId::from("desk-1"),
            from: PathKind::Lan,
            to: PathKind::RelayQuic,
        }]
    );

    app.world_mut().write_message(ProbeSampleRecorded {
        device_id: DeviceId::from("desk-1"),
        kind: PathKind::DirectUdp,
        endpoint: "203.0.113.10:4433".to_string(),
        outcome: ProbeOutcome::Succeeded,
        rtt_ms: Some(14),
        now_ms: 1_200,
    });
    app.update();

    let (_, reprobed_path, reprobed_presence, _) = peer_state(&mut app, "desk-1");
    let reprobed_path = reprobed_path.expect("reprobed direct path");
    assert_eq!(reprobed_path.kind, PathKind::DirectUdp);
    assert_eq!(reprobed_path.session_id, before_path.session_id);
    assert_eq!(reprobed_presence, PeerPresence::Direct);

    let upgrades = drain_messages::<PathUpgraded>(&mut app);
    assert_eq!(
        upgrades,
        vec![PathUpgraded {
            device_id: DeviceId::from("desk-1"),
            from: PathKind::RelayQuic,
            to: PathKind::DirectUdp,
            rtt_ms: 14,
        }]
    );
}

#[test]
fn udp_blocked_triggers_tcp443_fallback() {
    let mut app = build_app(5_000, 1_000);
    sync_and_connect(&mut app, "desk-1");

    let (_, initial_path, _, _) = peer_state(&mut app, "desk-1");
    let initial_path = initial_path.expect("relay quic active");
    assert_eq!(initial_path.kind, PathKind::RelayQuic);

    app.world_mut().write_message(ProbeSampleRecorded {
        device_id: DeviceId::from("desk-1"),
        kind: PathKind::DirectUdp,
        endpoint: "203.0.113.10:4433".to_string(),
        outcome: ProbeOutcome::TimedOut,
        rtt_ms: None,
        now_ms: 1_050,
    });
    app.world_mut().write_message(ProbeSampleRecorded {
        device_id: DeviceId::from("desk-1"),
        kind: PathKind::RelayQuic,
        endpoint: "relay-us.vmux.ai:443".to_string(),
        outcome: ProbeOutcome::TimedOut,
        rtt_ms: None,
        now_ms: 1_050,
    });
    app.update();

    let (_, tcp_path, tcp_presence, _) = peer_state(&mut app, "desk-1");
    let tcp_path = tcp_path.expect("tcp 443 fallback active");
    assert_eq!(tcp_path.kind, PathKind::RelayTcp443);
    assert_eq!(tcp_path.endpoint, "https://relay-us.vmux.ai:443");
    assert_eq!(tcp_path.session_id, initial_path.session_id);
    assert_eq!(tcp_presence, PeerPresence::Degraded);

    let degradations = drain_messages::<PeerPathDegraded>(&mut app);
    assert_eq!(
        degradations,
        vec![PeerPathDegraded {
            device_id: DeviceId::from("desk-1"),
            from: PathKind::RelayQuic,
            to: PathKind::RelayTcp443,
        }]
    );
}

#[test]
fn nearest_relay_selects_lowest_rtt_region_with_cooldown() {
    let mut app = build_app(5_000, 1_000);
    for (id, url) in [
        ("us-west", "https://us-west.relay.vmux.ai"),
        ("us-east", "https://us-east.relay.vmux.ai"),
        ("eu-central", "https://eu-central.relay.vmux.ai"),
    ] {
        app.world_mut().spawn(RelayRegion {
            id: RelayRegionId::from(id),
            url: url.to_string(),
        });
    }

    app.world_mut().write_message(RelayProbeRecorded {
        region_id: RelayRegionId::from("us-east"),
        rtt_ms: 82,
        now_ms: 1_000,
    });
    app.world_mut().write_message(RelayProbeRecorded {
        region_id: RelayRegionId::from("us-west"),
        rtt_ms: 42,
        now_ms: 1_000,
    });
    app.update();

    let nearest = app
        .world_mut()
        .query_filtered::<&NearestRelay, With<LocalNode>>()
        .single(app.world())
        .expect("local node nearest relay")
        .0
        .clone();
    assert_eq!(nearest, Some(RelayRegionId::from("us-west")));
    assert_eq!(
        drain_messages::<NearestRelaySelected>(&mut app),
        vec![NearestRelaySelected {
            region_id: RelayRegionId::from("us-west"),
            rtt_ms: 42,
        }]
    );

    app.world_mut().write_message(RelayProbeRecorded {
        region_id: RelayRegionId::from("eu-central"),
        rtt_ms: 16,
        now_ms: 2_500,
    });
    app.update();

    let nearest = app
        .world_mut()
        .query_filtered::<&NearestRelay, With<LocalNode>>()
        .single(app.world())
        .expect("local node nearest relay")
        .0
        .clone();
    assert_eq!(nearest, Some(RelayRegionId::from("us-west")));
    assert!(drain_messages::<NearestRelaySelected>(&mut app).is_empty());

    app.world_mut()
        .write_message(AdvanceNetClock { now_ms: 6_000 });
    app.update();

    let nearest = app
        .world_mut()
        .query_filtered::<&NearestRelay, With<LocalNode>>()
        .single(app.world())
        .expect("local node nearest relay")
        .0
        .clone();
    assert_eq!(nearest, Some(RelayRegionId::from("eu-central")));
    assert_eq!(
        drain_messages::<NearestRelaySelected>(&mut app),
        vec![NearestRelaySelected {
            region_id: RelayRegionId::from("eu-central"),
            rtt_ms: 16,
        }]
    );
}

#[test]
fn peer_revocation_marks_revoked_and_rejects_reconnect() {
    let mut app = build_app(5_000, 1_000);
    sync_and_connect(&mut app, "desk-1");

    let (_, initial_path, initial_presence, revoked) = peer_state(&mut app, "desk-1");
    assert!(initial_path.is_some());
    assert_eq!(initial_presence, PeerPresence::Relayed);
    assert!(!revoked);

    app.world_mut().write_message(PeerRevokeRequested {
        device_id: DeviceId::from("desk-1"),
    });
    app.update();

    let (_, revoked_path, revoked_presence, is_revoked) = peer_state(&mut app, "desk-1");
    assert!(revoked_path.is_none());
    assert_eq!(revoked_presence, PeerPresence::Revoked);
    assert!(is_revoked);
    assert_eq!(
        drain_messages::<PeerRevoked>(&mut app),
        vec![PeerRevoked {
            device_id: DeviceId::from("desk-1"),
        }]
    );

    app.world_mut().write_message(PeerConnectRequested {
        device_id: DeviceId::from("desk-1"),
    });
    app.world_mut().write_message(ProbeSampleRecorded {
        device_id: DeviceId::from("desk-1"),
        kind: PathKind::Lan,
        endpoint: "192.168.1.42:4433".to_string(),
        outcome: ProbeOutcome::Succeeded,
        rtt_ms: Some(1),
        now_ms: 2_000,
    });
    app.update();

    let (_, after_reconnect_path, after_reconnect_presence, still_revoked) =
        peer_state(&mut app, "desk-1");
    assert!(after_reconnect_path.is_none());
    assert_eq!(after_reconnect_presence, PeerPresence::Revoked);
    assert!(still_revoked);
    assert!(drain_messages::<PathUpgraded>(&mut app).is_empty());

    for component_id in [
        app.world_mut().register_component::<Revoked>(),
        app.world_mut().register_component::<ProbeState>(),
        app.world_mut().register_component::<RttSample>(),
        app.world_mut().register_component::<RegionRtt>(),
    ] {
        assert_eq!(
            app.world()
                .components()
                .get_info(component_id)
                .expect("component info")
                .storage_type(),
            StorageType::SparseSet
        );
    }
}
