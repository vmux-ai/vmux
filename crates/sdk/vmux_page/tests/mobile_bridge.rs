#![cfg(feature = "bridge")]

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::channel::{ChannelSender, MessageSender};
use vmux_page::bridge::{
    AppLifecycleChanged, AppLifecycleState, BRIDGE_PROTOCOL_VERSION, BridgeBackend,
    BridgeHostCommand, BridgeHostEnvelope, BridgeNativeEnvelope, BridgeNativeEvent,
    BridgeNativeJson, BridgeOperation, BridgeOutboundChannel, BridgePlugin, BridgeRecorder,
    BridgeScript, BridgeSet, DevicePermission, KeepAwake, KeepAwakeChanged, KeyboardMetricsChanged,
    NetworkReachability, NetworkReachabilityChanged, OpenAppSettingsRequested,
    OrientationLockRequested, PermissionKind, PermissionRequested, PermissionStatus,
    PermissionStatusChanged, ScreenOrientation, SoftKeyboardMetrics, SystemBarsStyle,
    SystemBarsUpdated,
};

#[derive(Resource, Default)]
struct ObservedPermissions(Vec<PermissionStatusChanged>);

#[derive(Resource, Default)]
struct ReadPermissions(Vec<PermissionStatusChanged>);

#[derive(Resource, Default)]
struct ObservedKeyboards(Vec<KeyboardMetricsChanged>);

#[derive(Resource, Default)]
struct ReadKeyboards(Vec<KeyboardMetricsChanged>);

#[derive(Resource, Default)]
struct ObservedLifecycles(Vec<AppLifecycleChanged>);

#[derive(Resource, Default)]
struct ObservedNetworks(Vec<NetworkReachabilityChanged>);

#[derive(Resource, Default)]
struct ObservedSystemBars(Vec<SystemBarsUpdated>);

#[derive(Resource, Default)]
struct ObservedOrientations(Vec<OrientationLockRequested>);

#[derive(Resource, Default)]
struct ObservedKeepAwakes(Vec<KeepAwakeChanged>);

fn test_app(backend: BridgeBackend) -> App {
    let mut app = App::new();
    app.add_plugins(BridgePlugin)
        .insert_resource(backend)
        .init_resource::<ObservedPermissions>()
        .init_resource::<ReadPermissions>()
        .init_resource::<ObservedKeyboards>()
        .init_resource::<ReadKeyboards>()
        .init_resource::<ObservedLifecycles>()
        .init_resource::<ObservedNetworks>()
        .init_resource::<ObservedSystemBars>()
        .init_resource::<ObservedOrientations>()
        .init_resource::<ObservedKeepAwakes>()
        .add_observer(on_permission_status)
        .add_observer(on_keyboard_metrics)
        .add_observer(on_app_lifecycle)
        .add_observer(on_network_reachability)
        .add_observer(on_bars)
        .add_observer(on_orientation_lock)
        .add_observer(on_keep_awake)
        .add_systems(
            Update,
            (read_permissions, read_keyboards).after(BridgeSet::Apply),
        );
    app
}

fn on_permission_status(
    trigger: On<PermissionStatusChanged>,
    mut out: ResMut<ObservedPermissions>,
) {
    out.0.push(*trigger.event());
}

fn read_permissions(
    mut reader: MessageReader<PermissionStatusChanged>,
    mut out: ResMut<ReadPermissions>,
) {
    for event in reader.read() {
        out.0.push(*event);
    }
}

fn on_keyboard_metrics(trigger: On<KeyboardMetricsChanged>, mut out: ResMut<ObservedKeyboards>) {
    out.0.push(*trigger.event());
}

fn read_keyboards(
    mut reader: MessageReader<KeyboardMetricsChanged>,
    mut out: ResMut<ReadKeyboards>,
) {
    for event in reader.read() {
        out.0.push(*event);
    }
}

fn on_app_lifecycle(trigger: On<AppLifecycleChanged>, mut out: ResMut<ObservedLifecycles>) {
    out.0.push(*trigger.event());
}

fn on_network_reachability(
    trigger: On<NetworkReachabilityChanged>,
    mut out: ResMut<ObservedNetworks>,
) {
    out.0.push(*trigger.event());
}

fn on_bars(trigger: On<SystemBarsUpdated>, mut out: ResMut<ObservedSystemBars>) {
    out.0.push(*trigger.event());
}

fn on_orientation_lock(
    trigger: On<OrientationLockRequested>,
    mut out: ResMut<ObservedOrientations>,
) {
    out.0.push(*trigger.event());
}

fn on_keep_awake(trigger: On<KeepAwakeChanged>, mut out: ResMut<ObservedKeepAwakes>) {
    out.0.push(*trigger.event());
}

fn permission_status(app: &mut App, kind: PermissionKind) -> PermissionStatus {
    let matches: Vec<PermissionStatus> = app
        .world_mut()
        .query::<&DevicePermission>()
        .iter(app.world())
        .filter(|permission| permission.kind == kind)
        .map(|permission| permission.status)
        .collect();
    assert_eq!(
        matches.len(),
        1,
        "expected exactly one DevicePermission entity for {kind:?}"
    );
    matches[0]
}

#[test]
fn wire_json_roundtrips_for_mobile_device_envelopes() {
    let host_envelopes = [
        BridgeHostEnvelope::from(&PermissionRequested {
            request_id: 10,
            kind: PermissionKind::Camera,
        }),
        BridgeHostEnvelope::from(&PermissionRequested {
            request_id: 11,
            kind: PermissionKind::Photos,
        }),
        BridgeHostEnvelope::from(&PermissionRequested {
            request_id: 12,
            kind: PermissionKind::Microphone,
        }),
        BridgeHostEnvelope::from(&PermissionRequested {
            request_id: 13,
            kind: PermissionKind::Notifications,
        }),
        BridgeHostEnvelope::from(&PermissionRequested {
            request_id: 14,
            kind: PermissionKind::Location,
        }),
        BridgeHostEnvelope::from(&OpenAppSettingsRequested { request_id: 20 }),
        BridgeHostEnvelope::from(&SystemBarsUpdated {
            style: SystemBarsStyle::Auto,
            translucent: false,
        }),
        BridgeHostEnvelope::from(&SystemBarsUpdated {
            style: SystemBarsStyle::Light,
            translucent: true,
        }),
        BridgeHostEnvelope::from(&SystemBarsUpdated {
            style: SystemBarsStyle::Dark,
            translucent: true,
        }),
        BridgeHostEnvelope::from(&OrientationLockRequested {
            orientation: ScreenOrientation::Auto,
        }),
        BridgeHostEnvelope::from(&OrientationLockRequested {
            orientation: ScreenOrientation::Portrait,
        }),
        BridgeHostEnvelope::from(&OrientationLockRequested {
            orientation: ScreenOrientation::Landscape,
        }),
        BridgeHostEnvelope::from(&KeepAwakeChanged { enabled: true }),
        BridgeHostEnvelope::from(&KeepAwakeChanged { enabled: false }),
    ];
    for envelope in &host_envelopes {
        assert_eq!(envelope.version, BRIDGE_PROTOCOL_VERSION);
        let json = String::try_from(envelope).expect("encode host envelope");
        let decoded = BridgeHostEnvelope::try_from(json.as_str()).expect("decode host envelope");
        assert_eq!(&decoded, envelope);
    }

    let native_envelopes = [
        BridgeNativeEnvelope::from(PermissionStatusChanged {
            request_id: Some(10),
            kind: PermissionKind::Camera,
            status: PermissionStatus::Granted,
        }),
        BridgeNativeEnvelope::from(PermissionStatusChanged {
            request_id: None,
            kind: PermissionKind::Location,
            status: PermissionStatus::Restricted,
        }),
        BridgeNativeEnvelope::from(PermissionStatusChanged {
            request_id: None,
            kind: PermissionKind::Microphone,
            status: PermissionStatus::Denied,
        }),
        BridgeNativeEnvelope::from(PermissionStatusChanged {
            request_id: None,
            kind: PermissionKind::Photos,
            status: PermissionStatus::Unknown,
        }),
        BridgeNativeEnvelope::from(KeyboardMetricsChanged::from(SoftKeyboardMetrics {
            visible: true,
            height: 312.5,
            animation_duration_ms: 250,
        })),
        BridgeNativeEnvelope::from(AppLifecycleChanged::from(AppLifecycleState::Foreground)),
        BridgeNativeEnvelope::from(AppLifecycleChanged::from(AppLifecycleState::Inactive)),
        BridgeNativeEnvelope::from(AppLifecycleChanged::from(AppLifecycleState::Background)),
        BridgeNativeEnvelope::from(NetworkReachabilityChanged::from(
            NetworkReachability::Unknown,
        )),
        BridgeNativeEnvelope::from(NetworkReachabilityChanged::from(
            NetworkReachability::Offline,
        )),
        BridgeNativeEnvelope::from(NetworkReachabilityChanged::from(NetworkReachability::Wifi)),
        BridgeNativeEnvelope::from(NetworkReachabilityChanged::from(
            NetworkReachability::Cellular,
        )),
        BridgeNativeEnvelope::from(NetworkReachabilityChanged::from(
            NetworkReachability::Ethernet,
        )),
    ];
    for envelope in &native_envelopes {
        assert_eq!(envelope.version, BRIDGE_PROTOCOL_VERSION);
        let json = String::try_from(envelope).expect("encode native envelope");
        let decoded =
            BridgeNativeEnvelope::try_from(json.as_str()).expect("decode native envelope");
        assert_eq!(&decoded, envelope);
    }

    let raw_permission = "{\"version\":1,\"event\":{\"type\":\"permission_status_changed\",\"request_id\":77,\"kind\":\"notifications\",\"status\":\"granted\"}}";
    assert_eq!(
        BridgeNativeEnvelope::try_from(raw_permission).expect("parse permission JSON"),
        BridgeNativeEnvelope {
            version: BRIDGE_PROTOCOL_VERSION,
            event: BridgeNativeEvent::PermissionStatusChanged {
                request_id: Some(77),
                kind: PermissionKind::Notifications,
                status: PermissionStatus::Granted,
            },
        }
    );
}

#[test]
fn permission_entities_initialize_and_reconcile_across_requests_and_events() {
    let mut app = test_app(BridgeBackend::Scripted);

    for kind in [
        PermissionKind::Camera,
        PermissionKind::Photos,
        PermissionKind::Microphone,
        PermissionKind::Notifications,
        PermissionKind::Location,
    ] {
        assert_eq!(permission_status(&mut app, kind), PermissionStatus::Unknown);
    }

    app.world_mut()
        .resource_mut::<BridgeScript>()
        .permission_responses
        .push_back(PermissionStatusChanged {
            request_id: None,
            kind: PermissionKind::Camera,
            status: PermissionStatus::Granted,
        });
    app.world_mut().write_message(PermissionRequested {
        request_id: 101,
        kind: PermissionKind::Camera,
    });

    app.update();

    assert_eq!(
        permission_status(&mut app, PermissionKind::Camera),
        PermissionStatus::Granted
    );
    let expected = PermissionStatusChanged {
        request_id: Some(101),
        kind: PermissionKind::Camera,
        status: PermissionStatus::Granted,
    };
    assert_eq!(
        app.world().resource::<ObservedPermissions>().0,
        vec![expected]
    );
    assert_eq!(app.world().resource::<ReadPermissions>().0, vec![expected]);
    assert_eq!(
        app.world().resource::<BridgeRecorder>().commands,
        vec![BridgeHostEnvelope {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::RequestPermission {
                request_id: 101,
                kind: PermissionKind::Camera,
            },
        }]
    );
    assert_eq!(
        app.world_mut()
            .query::<&BridgeOperation>()
            .iter(app.world())
            .count(),
        0
    );

    let updates = [
        PermissionStatusChanged {
            request_id: None,
            kind: PermissionKind::Camera,
            status: PermissionStatus::Denied,
        },
        PermissionStatusChanged {
            request_id: None,
            kind: PermissionKind::Location,
            status: PermissionStatus::Restricted,
        },
        PermissionStatusChanged {
            request_id: None,
            kind: PermissionKind::Microphone,
            status: PermissionStatus::Granted,
        },
    ];
    for update in updates {
        app.world_mut()
            .resource_mut::<BridgeScript>()
            .queued_envelopes
            .push_back(BridgeNativeEnvelope::from(update));
    }

    app.update();

    assert_eq!(
        permission_status(&mut app, PermissionKind::Camera),
        PermissionStatus::Denied
    );
    assert_eq!(
        permission_status(&mut app, PermissionKind::Location),
        PermissionStatus::Restricted
    );
    assert_eq!(
        permission_status(&mut app, PermissionKind::Microphone),
        PermissionStatus::Granted
    );
    assert_eq!(
        app.world_mut()
            .query::<&DevicePermission>()
            .iter(app.world())
            .count(),
        5
    );
}

#[test]
fn permission_reconciliation_handles_missing_entity_and_duplicate_requests() {
    let mut app = test_app(BridgeBackend::Recorded);

    let photos_entity = app
        .world_mut()
        .query::<(Entity, &DevicePermission)>()
        .iter(app.world())
        .find(|(_, permission)| permission.kind == PermissionKind::Photos)
        .map(|(entity, _)| entity)
        .expect("Photos permission entity");
    app.world_mut().despawn(photos_entity);

    app.world_mut().write_message(PermissionStatusChanged {
        request_id: None,
        kind: PermissionKind::Photos,
        status: PermissionStatus::Denied,
    });
    app.world_mut().write_message(PermissionStatusChanged {
        request_id: None,
        kind: PermissionKind::Photos,
        status: PermissionStatus::Granted,
    });

    app.update();

    assert_eq!(
        permission_status(&mut app, PermissionKind::Photos),
        PermissionStatus::Granted
    );
    assert_eq!(
        app.world_mut()
            .query::<&DevicePermission>()
            .iter(app.world())
            .count(),
        5
    );

    app.world_mut().write_message(PermissionRequested {
        request_id: 700,
        kind: PermissionKind::Notifications,
    });
    app.world_mut().write_message(PermissionRequested {
        request_id: 700,
        kind: PermissionKind::Notifications,
    });

    app.update();

    assert_eq!(app.world().resource::<BridgeRecorder>().commands.len(), 1);
    assert_eq!(
        app.world_mut()
            .query::<&BridgeOperation>()
            .iter(app.world())
            .count(),
        1
    );

    app.world_mut().write_message(PermissionStatusChanged {
        request_id: Some(700),
        kind: PermissionKind::Notifications,
        status: PermissionStatus::Granted,
    });

    app.update();

    assert_eq!(
        permission_status(&mut app, PermissionKind::Notifications),
        PermissionStatus::Granted
    );
    assert_eq!(
        app.world_mut()
            .query::<&BridgeOperation>()
            .iter(app.world())
            .count(),
        0
    );
}

#[test]
fn open_app_settings_dispatches_in_recorded_and_native_modes() {
    let mut recorded = test_app(BridgeBackend::Recorded);
    recorded
        .world_mut()
        .write_message(OpenAppSettingsRequested { request_id: 55 });
    recorded.update();

    assert_eq!(
        recorded.world().resource::<BridgeRecorder>().commands,
        vec![BridgeHostEnvelope {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::OpenAppSettings { request_id: 55 },
        }]
    );

    let mut native = test_app(BridgeBackend::Native);
    let (outbound_tx, outbound_rx) = ChannelSender::<String>::unbounded();
    native.insert_resource(BridgeOutboundChannel(outbound_tx));
    native
        .world_mut()
        .write_message(OpenAppSettingsRequested { request_id: 88 });
    native.update();

    let encoded = outbound_rx.drain();
    assert_eq!(encoded.len(), 1);
    assert_eq!(
        BridgeHostEnvelope::try_from(encoded[0].as_str()).expect("valid settings JSON"),
        BridgeHostEnvelope {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::OpenAppSettings { request_id: 88 },
        }
    );
}

#[test]
fn soft_keyboard_metrics_update_from_native_json_script_and_direct_message() {
    let mut app = test_app(BridgeBackend::Native);
    assert_eq!(
        *app.world_mut()
            .query::<&SoftKeyboardMetrics>()
            .single(app.world())
            .expect("single SoftKeyboardMetrics"),
        SoftKeyboardMetrics::default()
    );

    let shown = SoftKeyboardMetrics {
        visible: true,
        height: 336.0,
        animation_duration_ms: 250,
    };
    let shown_json = String::try_from(&BridgeNativeEnvelope::from(KeyboardMetricsChanged::from(
        shown,
    )))
    .expect("encode keyboard metrics");
    let json_sender = app
        .world()
        .resource::<MessageSender<BridgeNativeJson>>()
        .clone();
    json_sender
        .send(BridgeNativeJson { json: shown_json })
        .expect("send keyboard metrics JSON");

    app.update();

    assert_eq!(
        *app.world_mut()
            .query::<&SoftKeyboardMetrics>()
            .single(app.world())
            .expect("single SoftKeyboardMetrics"),
        shown
    );
    assert_eq!(
        app.world().resource::<ObservedKeyboards>().0,
        vec![KeyboardMetricsChanged::from(shown)]
    );
    assert_eq!(
        app.world().resource::<ReadKeyboards>().0,
        vec![KeyboardMetricsChanged::from(shown)]
    );

    let hidden = SoftKeyboardMetrics {
        visible: false,
        height: 0.0,
        animation_duration_ms: 200,
    };
    app.world_mut()
        .write_message(KeyboardMetricsChanged::from(hidden));
    app.update();

    assert_eq!(
        *app.world_mut()
            .query::<&SoftKeyboardMetrics>()
            .single(app.world())
            .expect("single SoftKeyboardMetrics"),
        hidden
    );
    assert_eq!(app.world().resource::<ObservedKeyboards>().0.len(), 2);
}

#[test]
fn app_lifecycle_transitions_update_component_and_trigger_observers() {
    let mut app = test_app(BridgeBackend::Scripted);
    assert_eq!(
        *app.world_mut()
            .query::<&AppLifecycleState>()
            .single(app.world())
            .expect("single AppLifecycleState"),
        AppLifecycleState::Foreground
    );

    let transitions = [
        AppLifecycleState::Inactive,
        AppLifecycleState::Background,
        AppLifecycleState::Foreground,
    ];
    for state in transitions {
        app.world_mut()
            .resource_mut::<BridgeScript>()
            .queued_envelopes
            .push_back(BridgeNativeEnvelope::from(AppLifecycleChanged::from(state)));
        app.update();
        assert_eq!(
            *app.world_mut()
                .query::<&AppLifecycleState>()
                .single(app.world())
                .expect("single AppLifecycleState"),
            state
        );
    }

    assert_eq!(
        app.world().resource::<ObservedLifecycles>().0,
        vec![
            AppLifecycleChanged::from(AppLifecycleState::Inactive),
            AppLifecycleChanged::from(AppLifecycleState::Background),
            AppLifecycleChanged::from(AppLifecycleState::Foreground),
        ]
    );
}

#[test]
fn network_reachability_transitions_update_component_and_trigger_observers() {
    let mut app = test_app(BridgeBackend::Scripted);
    assert_eq!(
        *app.world_mut()
            .query::<&NetworkReachability>()
            .single(app.world())
            .expect("single NetworkReachability"),
        NetworkReachability::Unknown
    );

    let states = [
        NetworkReachability::Wifi,
        NetworkReachability::Cellular,
        NetworkReachability::Offline,
        NetworkReachability::Ethernet,
    ];
    for reachability in states {
        app.world_mut()
            .resource_mut::<BridgeScript>()
            .queued_envelopes
            .push_back(BridgeNativeEnvelope::from(
                NetworkReachabilityChanged::from(reachability),
            ));
        app.update();
        assert_eq!(
            *app.world_mut()
                .query::<&NetworkReachability>()
                .single(app.world())
                .expect("single NetworkReachability"),
            reachability
        );
    }

    assert_eq!(
        app.world().resource::<ObservedNetworks>().0,
        states
            .into_iter()
            .map(NetworkReachabilityChanged::from)
            .collect::<Vec<_>>()
    );
}

#[test]
fn device_display_controls_dispatch_commands_update_components_and_do_not_echo() {
    let mut app = test_app(BridgeBackend::Recorded);

    assert_eq!(
        *app.world_mut()
            .query::<&SystemBarsStyle>()
            .single(app.world())
            .expect("single SystemBarsStyle"),
        SystemBarsStyle::Auto
    );
    assert_eq!(
        *app.world_mut()
            .query::<&ScreenOrientation>()
            .single(app.world())
            .expect("single ScreenOrientation"),
        ScreenOrientation::Auto
    );
    assert_eq!(
        *app.world_mut()
            .query::<&KeepAwake>()
            .single(app.world())
            .expect("single KeepAwake"),
        KeepAwake { enabled: false }
    );

    app.world_mut().write_message(SystemBarsUpdated {
        style: SystemBarsStyle::Dark,
        translucent: true,
    });
    app.world_mut().write_message(OrientationLockRequested {
        orientation: ScreenOrientation::Landscape,
    });
    app.world_mut()
        .write_message(KeepAwakeChanged { enabled: true });

    app.update();

    assert_eq!(
        *app.world_mut()
            .query::<&SystemBarsStyle>()
            .single(app.world())
            .expect("single SystemBarsStyle"),
        SystemBarsStyle::Dark
    );
    assert_eq!(
        *app.world_mut()
            .query::<&ScreenOrientation>()
            .single(app.world())
            .expect("single ScreenOrientation"),
        ScreenOrientation::Landscape
    );
    assert_eq!(
        *app.world_mut()
            .query::<&KeepAwake>()
            .single(app.world())
            .expect("single KeepAwake"),
        KeepAwake { enabled: true }
    );
    assert_eq!(
        app.world().resource::<ObservedSystemBars>().0,
        vec![SystemBarsUpdated {
            style: SystemBarsStyle::Dark,
            translucent: true,
        }]
    );
    assert_eq!(
        app.world().resource::<ObservedOrientations>().0,
        vec![OrientationLockRequested {
            orientation: ScreenOrientation::Landscape,
        }]
    );
    assert_eq!(
        app.world().resource::<ObservedKeepAwakes>().0,
        vec![KeepAwakeChanged { enabled: true }]
    );

    let commands = &app.world().resource::<BridgeRecorder>().commands;
    assert_eq!(commands.len(), 3);
    assert!(commands.contains(&BridgeHostEnvelope {
        version: BRIDGE_PROTOCOL_VERSION,
        command: BridgeHostCommand::UpdateSystemBars {
            style: SystemBarsStyle::Dark,
            translucent: true,
        },
    }));
    assert!(commands.contains(&BridgeHostEnvelope {
        version: BRIDGE_PROTOCOL_VERSION,
        command: BridgeHostCommand::LockOrientation {
            orientation: ScreenOrientation::Landscape,
        },
    }));
    assert!(commands.contains(&BridgeHostEnvelope {
        version: BRIDGE_PROTOCOL_VERSION,
        command: BridgeHostCommand::SetKeepAwake { enabled: true },
    }));

    app.update();

    assert_eq!(app.world().resource::<BridgeRecorder>().commands.len(), 3);
    assert_eq!(app.world().resource::<ObservedSystemBars>().0.len(), 1);
    assert_eq!(app.world().resource::<ObservedOrientations>().0.len(), 1);
    assert_eq!(app.world().resource::<ObservedKeepAwakes>().0.len(), 1);

    app.world_mut().write_message(SystemBarsUpdated {
        style: SystemBarsStyle::Light,
        translucent: false,
    });
    app.world_mut().write_message(OrientationLockRequested {
        orientation: ScreenOrientation::Portrait,
    });
    app.world_mut()
        .write_message(KeepAwakeChanged { enabled: false });

    app.update();

    assert_eq!(
        *app.world_mut()
            .query::<&SystemBarsStyle>()
            .single(app.world())
            .expect("single SystemBarsStyle"),
        SystemBarsStyle::Light
    );
    assert_eq!(
        *app.world_mut()
            .query::<&ScreenOrientation>()
            .single(app.world())
            .expect("single ScreenOrientation"),
        ScreenOrientation::Portrait
    );
    assert_eq!(
        *app.world_mut()
            .query::<&KeepAwake>()
            .single(app.world())
            .expect("single KeepAwake"),
        KeepAwake { enabled: false }
    );
    assert_eq!(app.world().resource::<BridgeRecorder>().commands.len(), 6);
}
