#![cfg(feature = "ecs")]

use bevy_app::App;
use bevy_ecs::prelude::{Entity, Message, Messages, With};
use vmux_transport::{
    ActivePath, AdvanceNetClock, DeviceId, DeviceKeyRotateRequest, DeviceKeyRotated,
    DeviceListApplied, DeviceListApplyRequest, DeviceSyncPlugin, DeviceSyncRejected,
    DeviceSyncRejection, DeviceSyncState, LinkWatcherConfig, LinkWatcherPlugin, LinkWatcherState,
    LocalNode, MAX_TCP443_FRAME_BYTES, NearestRelay, NetClockMs, NetPlugin, NetworkGeneration,
    NetworkLinkChanged, NodeDeviceId, PathKind, Peer, PeerConnectRequested, PeerListSynced,
    PeerPresence, PeerPublicKey, PeerRevoked, ProbeOutcome, ProbeSampleRecorded, RawLinkEvent,
    ReprobeRequested, Revoked, SwitchCooldown, SyncedCandidateDescriptor, SyncedDeviceDescriptor,
    SyncedPeerDescriptor, Tcp443Frame, Tcp443FrameError,
};

fn build_app(debounce_ms: u64, initial_ms: u64) -> App {
    let mut app = App::new();
    app.add_plugins((NetPlugin, LinkWatcherPlugin, DeviceSyncPlugin));
    app.world_mut().spawn((
        LocalNode,
        NodeDeviceId::from("local-phone"),
        NetworkGeneration(0),
        SwitchCooldown {
            window_ms: 5_000,
            last_switch_ms: None,
        },
        NearestRelay(None),
        NetClockMs(initial_ms),
        LinkWatcherConfig { debounce_ms },
    ));
    app
}

fn drain_messages<M: Message + Clone>(app: &mut App) -> Vec<M> {
    let mut messages = app.world_mut().resource_mut::<Messages<M>>();
    messages.drain().collect()
}

fn peer_snapshot(
    app: &mut App,
    device: &str,
) -> (
    Entity,
    PeerPublicKey,
    Option<ActivePath>,
    PeerPresence,
    bool,
) {
    let target = DeviceId::from(device);
    let mut query = app.world_mut().query_filtered::<(
        Entity,
        &NodeDeviceId,
        &PeerPublicKey,
        Option<&ActivePath>,
        &PeerPresence,
        Option<&Revoked>,
    ), With<Peer>>();
    query
        .iter(app.world())
        .find(|(_, id, _, _, _, _)| id.0 == target)
        .map(|(entity, _, pk, active, presence, revoked)| {
            (
                entity,
                pk.clone(),
                active.cloned(),
                *presence,
                revoked.is_some(),
            )
        })
        .expect("peer entity exists")
}

#[test]
fn link_watcher_coalesces_rapid_flaps_into_single_network_link_changed() {
    let mut app = build_app(250, 1_000);
    app.world_mut().write_message(PeerListSynced {
        peers: vec![SyncedPeerDescriptor {
            device_id: DeviceId::from("desk-1"),
            public_key: PeerPublicKey::from([0x11; 32]).0,
            candidates: vec![
                SyncedCandidateDescriptor {
                    kind: PathKind::Lan,
                    endpoint: "192.168.1.42:4433".to_string(),
                },
                SyncedCandidateDescriptor {
                    kind: PathKind::RelayQuic,
                    endpoint: "relay-us.vmux.ai:443".to_string(),
                },
            ],
            revoked: false,
        }],
    });
    app.world_mut().write_message(PeerConnectRequested {
        device_id: DeviceId::from("desk-1"),
    });
    app.update();

    app.world_mut().write_message(ProbeSampleRecorded {
        device_id: DeviceId::from("desk-1"),
        kind: PathKind::Lan,
        endpoint: "192.168.1.42:4433".to_string(),
        outcome: ProbeOutcome::Succeeded,
        rtt_ms: Some(2),
        now_ms: 1_010,
    });
    app.update();
    let (_, _, active_before, presence_before, _) = peer_snapshot(&mut app, "desk-1");
    assert_eq!(active_before.expect("lan path").kind, PathKind::Lan);
    assert_eq!(presence_before, PeerPresence::Direct);
    let _ = drain_messages::<NetworkLinkChanged>(&mut app);
    let _ = drain_messages::<ReprobeRequested>(&mut app);

    app.world_mut().write_message(RawLinkEvent {
        interface_name: "en0".to_string(),
        generation_tag: 1,
        available: false,
        timestamp_ms: 1_100,
    });
    app.world_mut().write_message(RawLinkEvent {
        interface_name: "pdp_ip0".to_string(),
        generation_tag: 2,
        available: true,
        timestamp_ms: 1_160,
    });
    app.world_mut().write_message(RawLinkEvent {
        interface_name: "en0".to_string(),
        generation_tag: 3,
        available: true,
        timestamp_ms: 1_240,
    });
    app.update();

    assert!(drain_messages::<NetworkLinkChanged>(&mut app).is_empty());
    assert!(drain_messages::<ReprobeRequested>(&mut app).is_empty());
    let generation = app
        .world_mut()
        .query_filtered::<&NetworkGeneration, With<LocalNode>>()
        .single(app.world())
        .expect("local node generation")
        .0;
    assert_eq!(generation, 0);

    app.world_mut()
        .write_message(AdvanceNetClock { now_ms: 1_489 });
    app.update();
    assert!(drain_messages::<NetworkLinkChanged>(&mut app).is_empty());

    app.world_mut()
        .write_message(AdvanceNetClock { now_ms: 1_490 });
    app.update();

    assert_eq!(
        drain_messages::<NetworkLinkChanged>(&mut app),
        vec![NetworkLinkChanged]
    );
    let generation = app
        .world_mut()
        .query_filtered::<&NetworkGeneration, With<LocalNode>>()
        .single(app.world())
        .expect("local node generation")
        .0;
    assert_eq!(generation, 1);
    assert_eq!(
        drain_messages::<ReprobeRequested>(&mut app),
        vec![ReprobeRequested {
            device_id: DeviceId::from("desk-1"),
            generation: 1,
        }]
    );
    let (_, _, active_after, presence_after, _) = peer_snapshot(&mut app, "desk-1");
    assert_eq!(
        active_after.expect("relay fallback").kind,
        PathKind::RelayQuic
    );
    assert_eq!(presence_after, PeerPresence::Relayed);

    let watcher = app
        .world_mut()
        .query::<&LinkWatcherState>()
        .single(app.world())
        .expect("watcher state")
        .clone();
    assert_eq!(watcher.coalesced_events, 2);
    assert_eq!(watcher.emitted_changes, 1);
    assert_eq!(watcher.last_interface.as_deref(), Some("en0"));
    assert_eq!(watcher.last_generation_tag, Some(3));
    assert_eq!(watcher.last_available, Some(true));
    assert!(watcher.pending_since_ms.is_none());

    app.world_mut().write_message(RawLinkEvent {
        interface_name: "en0".to_string(),
        generation_tag: 3,
        available: true,
        timestamp_ms: 1_800,
    });
    app.world_mut()
        .write_message(AdvanceNetClock { now_ms: 2_200 });
    app.update();
    assert!(drain_messages::<NetworkLinkChanged>(&mut app).is_empty());
}

#[test]
fn device_sync_enforces_monotonic_sequence_rotation_and_revocation_propagation() {
    let mut app = build_app(250, 1_000);
    let key_v1 = [0x22; 32];
    let key_v2 = [0x33; 32];
    let phone_key = [0x10; 32];

    app.world_mut().write_message(DeviceListApplyRequest {
        sequence: 1,
        signer_device_id: "local-phone".to_string(),
        devices: vec![
            SyncedDeviceDescriptor {
                device_id: "local-phone".to_string(),
                public_key: phone_key,
                key_epoch: 1,
                revoked: false,
            },
            SyncedDeviceDescriptor {
                device_id: "desk-1".to_string(),
                public_key: key_v1,
                key_epoch: 1,
                revoked: false,
            },
        ],
    });
    app.update();

    assert_eq!(
        drain_messages::<DeviceListApplied>(&mut app),
        vec![DeviceListApplied {
            sequence: 1,
            trusted_count: 2,
        }]
    );
    assert!(drain_messages::<DeviceSyncRejected>(&mut app).is_empty());
    let sync_state = *app
        .world_mut()
        .query::<&DeviceSyncState>()
        .single(app.world())
        .expect("sync state");
    assert_eq!(sync_state.last_sequence, 1);

    app.world_mut().write_message(PeerConnectRequested {
        device_id: DeviceId::from("desk-1"),
    });
    app.update();
    let (_, pk_before, active_before, _, revoked_before) = peer_snapshot(&mut app, "desk-1");
    assert_eq!(pk_before, PeerPublicKey::from(key_v1));
    assert!(active_before.is_some());
    assert!(!revoked_before);

    app.world_mut().write_message(DeviceListApplyRequest {
        sequence: 1,
        signer_device_id: "local-phone".to_string(),
        devices: vec![],
    });
    app.update();
    assert_eq!(
        drain_messages::<DeviceSyncRejected>(&mut app),
        vec![DeviceSyncRejected {
            sequence: 1,
            reason: DeviceSyncRejection::StaleSequence,
        }]
    );
    assert!(drain_messages::<DeviceListApplied>(&mut app).is_empty());

    app.world_mut().write_message(DeviceKeyRotateRequest {
        device_id: "desk-1".to_string(),
        new_public_key: key_v2,
        new_epoch: 2,
    });
    app.update();
    assert_eq!(
        drain_messages::<DeviceKeyRotated>(&mut app),
        vec![DeviceKeyRotated {
            device_id: "desk-1".to_string(),
            new_epoch: 2,
        }]
    );
    assert!(drain_messages::<DeviceSyncRejected>(&mut app).is_empty());
    let (_, pk_after_rotate, _, _, _) = peer_snapshot(&mut app, "desk-1");
    assert_eq!(pk_after_rotate, PeerPublicKey::from(key_v2));

    app.world_mut().write_message(DeviceKeyRotateRequest {
        device_id: "desk-1".to_string(),
        new_public_key: [0x44; 32],
        new_epoch: 2,
    });
    app.world_mut().write_message(DeviceKeyRotateRequest {
        device_id: "desk-1".to_string(),
        new_public_key: [0x55; 32],
        new_epoch: 1,
    });
    app.update();
    assert_eq!(
        drain_messages::<DeviceSyncRejected>(&mut app),
        vec![
            DeviceSyncRejected {
                sequence: 1,
                reason: DeviceSyncRejection::KeyEpochDowngrade,
            },
            DeviceSyncRejected {
                sequence: 1,
                reason: DeviceSyncRejection::KeyEpochDowngrade,
            },
        ]
    );
    assert!(drain_messages::<DeviceKeyRotated>(&mut app).is_empty());
    let (_, pk_still_v2, _, _, _) = peer_snapshot(&mut app, "desk-1");
    assert_eq!(pk_still_v2, PeerPublicKey::from(key_v2));

    app.world_mut().write_message(DeviceListApplyRequest {
        sequence: 2,
        signer_device_id: "local-phone".to_string(),
        devices: vec![SyncedDeviceDescriptor {
            device_id: "desk-1".to_string(),
            public_key: key_v1,
            key_epoch: 1,
            revoked: false,
        }],
    });
    app.update();
    assert_eq!(
        drain_messages::<DeviceSyncRejected>(&mut app),
        vec![DeviceSyncRejected {
            sequence: 2,
            reason: DeviceSyncRejection::KeyEpochDowngrade,
        }]
    );
    let sync_state = *app
        .world_mut()
        .query::<&DeviceSyncState>()
        .single(app.world())
        .expect("sync state");
    assert_eq!(sync_state.last_sequence, 1);

    app.world_mut().write_message(DeviceListApplyRequest {
        sequence: 2,
        signer_device_id: "local-phone".to_string(),
        devices: vec![SyncedDeviceDescriptor {
            device_id: "desk-1".to_string(),
            public_key: key_v2,
            key_epoch: 2,
            revoked: true,
        }],
    });
    app.update();
    assert_eq!(
        drain_messages::<DeviceListApplied>(&mut app),
        vec![DeviceListApplied {
            sequence: 2,
            trusted_count: 1,
        }]
    );
    assert_eq!(
        drain_messages::<PeerRevoked>(&mut app),
        vec![PeerRevoked {
            device_id: DeviceId::from("desk-1"),
        }]
    );
    let (_, _, active_revoked, presence_revoked, is_revoked) = peer_snapshot(&mut app, "desk-1");
    assert!(active_revoked.is_none());
    assert_eq!(presence_revoked, PeerPresence::Revoked);
    assert!(is_revoked);

    app.world_mut().write_message(DeviceListApplyRequest {
        sequence: 3,
        signer_device_id: "desk-1".to_string(),
        devices: vec![SyncedDeviceDescriptor {
            device_id: "rogue-1".to_string(),
            public_key: [0x99; 32],
            key_epoch: 1,
            revoked: false,
        }],
    });
    app.update();
    assert_eq!(
        drain_messages::<DeviceSyncRejected>(&mut app),
        vec![DeviceSyncRejected {
            sequence: 3,
            reason: DeviceSyncRejection::RevokedSigner,
        }]
    );
    assert!(drain_messages::<DeviceListApplied>(&mut app).is_empty());
    let sync_state = *app
        .world_mut()
        .query::<&DeviceSyncState>()
        .single(app.world())
        .expect("sync state");
    assert_eq!(sync_state.last_sequence, 2);
}

#[test]
fn tcp443_frame_round_trips_and_rejects_malformed_or_oversize_inputs() {
    let data_frame = Tcp443Frame::Data(b"vmux-relay-tcp443-payload".to_vec());
    let encoded_data = Vec::from(&data_frame);
    assert_eq!(encoded_data[0], 1);
    assert_eq!(
        &encoded_data[1..5],
        &(b"vmux-relay-tcp443-payload".len() as u32).to_be_bytes()
    );
    assert_eq!(
        Tcp443Frame::try_from(encoded_data.as_slice()),
        Ok(data_frame)
    );

    let empty_data = Tcp443Frame::Data(Vec::new());
    let encoded_empty = Vec::from(&empty_data);
    assert_eq!(encoded_empty, vec![1, 0, 0, 0, 0]);
    assert_eq!(
        Tcp443Frame::try_from(encoded_empty.as_slice()),
        Ok(empty_data)
    );

    let keep_alive = Tcp443Frame::KeepAlive;
    let encoded_ka = Vec::from(&keep_alive);
    assert_eq!(encoded_ka, vec![2, 0, 0, 0, 0]);
    assert_eq!(Tcp443Frame::try_from(encoded_ka.as_slice()), Ok(keep_alive));

    let close = Tcp443Frame::Close;
    let encoded_close = Vec::from(&close);
    assert_eq!(encoded_close, vec![3, 0, 0, 0, 0]);
    assert_eq!(Tcp443Frame::try_from(encoded_close.as_slice()), Ok(close));

    assert_eq!(
        Tcp443Frame::try_from([1u8, 0, 0].as_slice()),
        Err(Tcp443FrameError::Truncated)
    );
    assert_eq!(
        Tcp443Frame::try_from([1u8, 0, 0, 0, 8, 1, 2, 3].as_slice()),
        Err(Tcp443FrameError::Truncated)
    );
    assert_eq!(
        Tcp443Frame::try_from([0x7f, 0, 0, 0, 0].as_slice()),
        Err(Tcp443FrameError::UnknownKind(0x7f))
    );

    let oversize_len = (MAX_TCP443_FRAME_BYTES as u32) + 1;
    let mut oversize_header = vec![1u8];
    oversize_header.extend_from_slice(&oversize_len.to_be_bytes());
    assert_eq!(
        Tcp443Frame::try_from(oversize_header.as_slice()),
        Err(Tcp443FrameError::Oversize {
            len: MAX_TCP443_FRAME_BYTES + 1,
            max: MAX_TCP443_FRAME_BYTES,
        })
    );

    let mut massive_header = vec![1u8];
    massive_header.extend_from_slice(&u32::MAX.to_be_bytes());
    assert_eq!(
        Tcp443Frame::try_from(massive_header.as_slice()),
        Err(Tcp443FrameError::Oversize {
            len: u32::MAX as usize,
            max: MAX_TCP443_FRAME_BYTES,
        })
    );

    assert_eq!(
        Tcp443Frame::try_from([2u8, 0, 0, 0, 4, 1, 2, 3, 4].as_slice()),
        Err(Tcp443FrameError::Oversize { len: 4, max: 0 })
    );
}
