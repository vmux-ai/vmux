#![cfg(feature = "bridge")]

use bevy_app::{App, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::channel::{ChannelSender, MessageSender};
use vmux_page::bridge::{
    BRIDGE_PROTOCOL_VERSION, BarcodeFormat, BarcodeScanCompleted, BarcodeScanRequest,
    BiometricAuthCompleted, BiometricAvailability, BiometricAvailabilityUpdated, BiometricKind,
    BridgeBackend, BridgeHostCommand, BridgeHostEnvelope, BridgeNativeEnvelope, BridgeNativeEvent,
    BridgeNativeJson, BridgeOperation, BridgeOutboundChannel, BridgePlugin, BridgeRecorder,
    BridgeScript, BridgeSet, BridgeWireError, BridgeWireErrorOccurred, HapticStyle,
    PushMessageReceived, PushRegistrationState, PushTokenReceived, RegisterPushRequest,
    RequestBiometricAuthRequest, SafeAreaInsets, SafeAreaInsetsUpdated, ShareContentCompleted,
    ShareContentRequest, TriggerHapticRequest,
};

#[derive(Resource, Default)]
struct ObservedBiometrics(Vec<BiometricAuthCompleted>);

#[derive(Resource, Default)]
struct ReadBiometrics(Vec<BiometricAuthCompleted>);

#[derive(Resource, Default)]
struct ObservedBarcodes(Vec<BarcodeScanCompleted>);

#[derive(Resource, Default)]
struct ReadBarcodes(Vec<BarcodeScanCompleted>);

#[derive(Resource, Default)]
struct ObservedShares(Vec<ShareContentCompleted>);

#[derive(Resource, Default)]
struct ObservedPushTokens(Vec<PushTokenReceived>);

#[derive(Resource, Default)]
struct ObservedPushMessages(Vec<PushMessageReceived>);

#[derive(Resource, Default)]
struct ReadPushMessages(Vec<PushMessageReceived>);

#[derive(Resource, Default)]
struct ObservedSafeAreas(Vec<SafeAreaInsetsUpdated>);

#[derive(Resource, Default)]
struct ObservedWireErrors(Vec<BridgeWireErrorOccurred>);

fn test_app(backend: BridgeBackend) -> App {
    let mut app = App::new();
    app.add_plugins(BridgePlugin)
        .insert_resource(backend)
        .init_resource::<ObservedBiometrics>()
        .init_resource::<ReadBiometrics>()
        .init_resource::<ObservedBarcodes>()
        .init_resource::<ReadBarcodes>()
        .init_resource::<ObservedShares>()
        .init_resource::<ObservedPushTokens>()
        .init_resource::<ObservedPushMessages>()
        .init_resource::<ReadPushMessages>()
        .init_resource::<ObservedSafeAreas>()
        .init_resource::<ObservedWireErrors>()
        .add_observer(on_biometric_completed)
        .add_observer(on_barcode_completed)
        .add_observer(on_share_completed)
        .add_observer(on_push_token)
        .add_observer(on_push_message)
        .add_observer(on_safe_area)
        .add_observer(on_wire_error)
        .add_systems(
            Update,
            (read_biometrics, read_barcodes, read_push_messages).after(BridgeSet::Apply),
        );
    app
}

fn on_biometric_completed(
    trigger: On<BiometricAuthCompleted>,
    mut out: ResMut<ObservedBiometrics>,
) {
    out.0.push(trigger.event().clone());
}

fn read_biometrics(
    mut reader: MessageReader<BiometricAuthCompleted>,
    mut out: ResMut<ReadBiometrics>,
) {
    for event in reader.read() {
        out.0.push(event.clone());
    }
}

fn on_barcode_completed(trigger: On<BarcodeScanCompleted>, mut out: ResMut<ObservedBarcodes>) {
    out.0.push(trigger.event().clone());
}

fn read_barcodes(mut reader: MessageReader<BarcodeScanCompleted>, mut out: ResMut<ReadBarcodes>) {
    for event in reader.read() {
        out.0.push(event.clone());
    }
}

fn on_share_completed(trigger: On<ShareContentCompleted>, mut out: ResMut<ObservedShares>) {
    out.0.push(trigger.event().clone());
}

fn on_push_token(trigger: On<PushTokenReceived>, mut out: ResMut<ObservedPushTokens>) {
    out.0.push(trigger.event().clone());
}

fn on_push_message(trigger: On<PushMessageReceived>, mut out: ResMut<ObservedPushMessages>) {
    out.0.push(trigger.event().clone());
}

fn read_push_messages(
    mut reader: MessageReader<PushMessageReceived>,
    mut out: ResMut<ReadPushMessages>,
) {
    for event in reader.read() {
        out.0.push(event.clone());
    }
}

fn on_safe_area(trigger: On<SafeAreaInsetsUpdated>, mut out: ResMut<ObservedSafeAreas>) {
    out.0.push(*trigger.event());
}

fn on_wire_error(trigger: On<BridgeWireErrorOccurred>, mut out: ResMut<ObservedWireErrors>) {
    out.0.push(trigger.event().clone());
}

#[test]
fn safe_area_insets_update_from_native_envelope_and_direct_message() {
    let mut app = test_app(BridgeBackend::Scripted);
    let notch = SafeAreaInsets {
        top: 59.0,
        right: 0.0,
        bottom: 34.0,
        left: 0.0,
    };
    app.world_mut()
        .resource_mut::<BridgeScript>()
        .queued_envelopes
        .push_back(BridgeNativeEnvelope::from(SafeAreaInsetsUpdated::from(
            notch,
        )));

    app.update();

    assert_eq!(
        *app.world_mut()
            .query::<&SafeAreaInsets>()
            .single(app.world())
            .expect("single SafeAreaInsets"),
        notch
    );
    assert_eq!(app.world().resource::<ObservedSafeAreas>().0.len(), 1);
    assert_eq!(
        app.world().resource::<ObservedSafeAreas>().0[0].insets,
        notch
    );

    let landscape = SafeAreaInsets {
        top: 0.0,
        right: 59.0,
        bottom: 21.0,
        left: 59.0,
    };
    app.world_mut()
        .write_message(SafeAreaInsetsUpdated::from(landscape));

    app.update();

    assert_eq!(
        *app.world_mut()
            .query::<&SafeAreaInsets>()
            .single(app.world())
            .expect("single SafeAreaInsets"),
        landscape
    );
    assert_eq!(app.world().resource::<ObservedSafeAreas>().0.len(), 2);
}

#[test]
fn haptics_dispatch_records_all_styles_and_emits_wire_commands() {
    let mut app = test_app(BridgeBackend::Recorded);
    let styles = [
        HapticStyle::Light,
        HapticStyle::Medium,
        HapticStyle::Heavy,
        HapticStyle::Selection,
        HapticStyle::Success,
        HapticStyle::Warning,
        HapticStyle::Error,
    ];
    for style in styles {
        app.world_mut()
            .write_message(TriggerHapticRequest { style });
    }

    app.update();

    let recorder = app.world().resource::<BridgeRecorder>();
    assert_eq!(recorder.haptics.len(), styles.len());
    assert_eq!(recorder.commands.len(), styles.len());
    for (index, style) in styles.iter().enumerate() {
        assert_eq!(
            recorder.haptics[index],
            TriggerHapticRequest { style: *style }
        );
        assert_eq!(
            recorder.commands[index],
            BridgeHostEnvelope {
                version: BRIDGE_PROTOCOL_VERSION,
                command: BridgeHostCommand::TriggerHaptic { style: *style },
            }
        );
    }
}

#[test]
fn biometric_auth_delivers_to_both_message_reader_and_observer() {
    let mut app = test_app(BridgeBackend::Scripted);
    app.world_mut()
        .resource_mut::<BridgeScript>()
        .queued_envelopes
        .push_back(BridgeNativeEnvelope::from(
            BiometricAvailabilityUpdated::from(BiometricAvailability {
                kind: BiometricKind::FaceId,
                enrolled: true,
                device_credential_available: true,
            }),
        ));
    app.world_mut()
        .resource_mut::<BridgeScript>()
        .biometric_responses
        .push_back(BiometricAuthCompleted {
            request_id: 0,
            authenticated: true,
            error: None,
        });
    app.world_mut().write_message(RequestBiometricAuthRequest {
        request_id: 42,
        reason: "Unlock vault".to_string(),
        allow_device_credential: true,
    });

    app.update();

    let availability = *app
        .world_mut()
        .query::<&BiometricAvailability>()
        .single(app.world())
        .expect("single BiometricAvailability");
    assert_eq!(availability.kind, BiometricKind::FaceId);
    assert!(availability.enrolled);
    assert!(availability.device_credential_available);

    let expected = BiometricAuthCompleted {
        request_id: 42,
        authenticated: true,
        error: None,
    };
    assert_eq!(
        app.world().resource::<ReadBiometrics>().0,
        vec![expected.clone()]
    );
    assert_eq!(
        app.world().resource::<ObservedBiometrics>().0,
        vec![expected]
    );

    let recorder = app.world().resource::<BridgeRecorder>();
    assert_eq!(
        recorder.commands,
        vec![BridgeHostEnvelope {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::RequestBiometricAuth {
                request_id: 42,
                reason: "Unlock vault".to_string(),
                allow_device_credential: true,
            },
        }]
    );

    let mut ops = app.world_mut().query::<&BridgeOperation>();
    assert_eq!(ops.iter(app.world()).count(), 0);
}

#[test]
fn biometric_auth_rejects_empty_reason_without_emitting_host_command() {
    let mut app = test_app(BridgeBackend::Recorded);
    app.world_mut().write_message(RequestBiometricAuthRequest {
        request_id: 99,
        reason: "   ".to_string(),
        allow_device_credential: false,
    });

    app.update();

    assert!(app.world().resource::<BridgeRecorder>().commands.is_empty());
    let observed = &app.world().resource::<ObservedBiometrics>().0;
    assert_eq!(observed.len(), 1);
    assert_eq!(observed[0].request_id, 99);
    assert!(!observed[0].authenticated);
    assert!(observed[0].error.is_some());
}

#[test]
fn share_sheet_request_and_completion_round_trip() {
    let mut app = test_app(BridgeBackend::Scripted);
    app.world_mut()
        .resource_mut::<BridgeScript>()
        .share_responses
        .push_back(ShareContentCompleted {
            request_id: 7,
            completed: true,
            error: None,
        });
    app.world_mut().write_message(ShareContentRequest {
        request_id: 7,
        title: Some("Vmux".to_string()),
        text: Some("Check out Vmux".to_string()),
        url: Some("https://vmux.ai".to_string()),
    });

    app.update();

    assert_eq!(
        app.world().resource::<ObservedShares>().0,
        vec![ShareContentCompleted {
            request_id: 7,
            completed: true,
            error: None,
        }]
    );
    assert_eq!(
        app.world().resource::<BridgeRecorder>().commands,
        vec![BridgeHostEnvelope {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::ShareContent {
                request_id: 7,
                title: Some("Vmux".to_string()),
                text: Some("Check out Vmux".to_string()),
                url: Some("https://vmux.ai".to_string()),
            },
        }]
    );
}

#[test]
fn barcode_scan_request_deduplicates_formats_and_delivers_completion() {
    let mut app = test_app(BridgeBackend::Scripted);
    app.world_mut()
        .resource_mut::<BridgeScript>()
        .barcode_responses
        .push_back(BarcodeScanCompleted {
            request_id: 11,
            value: Some("vmux://pair/abc123".to_string()),
            format: Some(BarcodeFormat::Qr),
            cancelled: false,
            error: None,
        });
    app.world_mut().write_message(BarcodeScanRequest {
        request_id: 11,
        formats: vec![BarcodeFormat::Qr, BarcodeFormat::Code128, BarcodeFormat::Qr],
    });

    app.update();

    let expected = BarcodeScanCompleted {
        request_id: 11,
        value: Some("vmux://pair/abc123".to_string()),
        format: Some(BarcodeFormat::Qr),
        cancelled: false,
        error: None,
    };
    assert_eq!(
        app.world().resource::<ReadBarcodes>().0,
        vec![expected.clone()]
    );
    assert_eq!(app.world().resource::<ObservedBarcodes>().0, vec![expected]);
    assert_eq!(
        app.world().resource::<BridgeRecorder>().commands,
        vec![BridgeHostEnvelope {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::ScanBarcode {
                request_id: 11,
                formats: vec![BarcodeFormat::Qr, BarcodeFormat::Code128],
            },
        }]
    );
}

#[test]
fn push_registration_token_and_message_delivery_work_end_to_end() {
    let mut app = test_app(BridgeBackend::Scripted);
    app.world_mut()
        .resource_mut::<BridgeScript>()
        .push_tokens
        .push_back(PushTokenReceived {
            token: "apns-token-987".to_string(),
        });
    app.world_mut().write_message(RegisterPushRequest);

    app.update();

    let state = app
        .world_mut()
        .query::<&PushRegistrationState>()
        .single(app.world())
        .expect("single PushRegistrationState")
        .clone();
    assert!(state.authorized);
    assert_eq!(state.token.as_deref(), Some("apns-token-987"));
    assert_eq!(
        app.world().resource::<ObservedPushTokens>().0,
        vec![PushTokenReceived {
            token: "apns-token-987".to_string(),
        }]
    );

    let push_msg = PushMessageReceived {
        title: Some("Build Finished".to_string()),
        body: Some("PR #989 passed CI".to_string()),
        payload_json: "{\"pr\":989}".to_string(),
    };
    app.world_mut()
        .resource_mut::<BridgeScript>()
        .queued_envelopes
        .push_back(BridgeNativeEnvelope::from(push_msg.clone()));

    app.update();

    assert_eq!(
        app.world().resource::<ReadPushMessages>().0,
        vec![push_msg.clone()]
    );
    assert_eq!(
        app.world().resource::<ObservedPushMessages>().0,
        vec![push_msg]
    );
}

#[test]
fn native_transport_channels_round_trip_json_envelopes() {
    let mut app = test_app(BridgeBackend::Native);
    let (outbound_tx, outbound_rx) = ChannelSender::<String>::unbounded();
    app.insert_resource(BridgeOutboundChannel(outbound_tx));

    app.world_mut().write_message(TriggerHapticRequest {
        style: HapticStyle::Selection,
    });
    app.world_mut().write_message(RequestBiometricAuthRequest {
        request_id: 500,
        reason: "Approve deploy".to_string(),
        allow_device_credential: false,
    });

    app.update();

    let encoded = outbound_rx.drain();
    assert_eq!(encoded.len(), 2);
    let commands: Vec<BridgeHostCommand> = encoded
        .iter()
        .map(|raw| {
            BridgeHostEnvelope::try_from(raw.as_str())
                .expect("valid host envelope JSON")
                .command
        })
        .collect();
    assert!(commands.contains(&BridgeHostCommand::TriggerHaptic {
        style: HapticStyle::Selection,
    }));
    assert!(commands.contains(&BridgeHostCommand::RequestBiometricAuth {
        request_id: 500,
        reason: "Approve deploy".to_string(),
        allow_device_credential: false,
    }));

    let native_json = String::try_from(&BridgeNativeEnvelope::from(BiometricAuthCompleted {
        request_id: 500,
        authenticated: true,
        error: None,
    }))
    .expect("encode native JSON");
    let json_sender = app
        .world()
        .resource::<MessageSender<BridgeNativeJson>>()
        .clone();
    json_sender
        .send(BridgeNativeJson { json: native_json })
        .expect("send native JSON");

    app.update();

    assert_eq!(
        app.world().resource::<ObservedBiometrics>().0,
        vec![BiometricAuthCompleted {
            request_id: 500,
            authenticated: true,
            error: None,
        }]
    );
}

#[test]
fn wire_json_envelopes_round_trip_and_reject_invalid_payloads() {
    let host_envelopes = [
        BridgeHostEnvelope::from(&TriggerHapticRequest {
            style: HapticStyle::Heavy,
        }),
        BridgeHostEnvelope::from(&RequestBiometricAuthRequest {
            request_id: 1,
            reason: "Confirm".to_string(),
            allow_device_credential: true,
        }),
        BridgeHostEnvelope::from(&ShareContentRequest {
            request_id: 2,
            title: Some("Title".to_string()),
            text: None,
            url: Some("https://vmux.ai".to_string()),
        }),
        BridgeHostEnvelope::from(&BarcodeScanRequest {
            request_id: 3,
            formats: vec![
                BarcodeFormat::Qr,
                BarcodeFormat::Ean13,
                BarcodeFormat::Code128,
                BarcodeFormat::Pdf417,
            ],
        }),
        BridgeHostEnvelope::from(&RegisterPushRequest),
    ];
    for envelope in &host_envelopes {
        let json = String::try_from(envelope).expect("serialize host envelope");
        let decoded = BridgeHostEnvelope::try_from(json.as_str()).expect("parse host envelope");
        assert_eq!(&decoded, envelope);
    }

    let native_envelopes = [
        BridgeNativeEnvelope::from(SafeAreaInsetsUpdated::from(SafeAreaInsets {
            top: 44.0,
            right: 0.0,
            bottom: 34.0,
            left: 0.0,
        })),
        BridgeNativeEnvelope::from(BiometricAvailabilityUpdated::from(BiometricAvailability {
            kind: BiometricKind::TouchId,
            enrolled: true,
            device_credential_available: false,
        })),
        BridgeNativeEnvelope::from(BiometricAuthCompleted {
            request_id: 1,
            authenticated: false,
            error: Some("cancelled".to_string()),
        }),
        BridgeNativeEnvelope::from(ShareContentCompleted {
            request_id: 2,
            completed: true,
            error: None,
        }),
        BridgeNativeEnvelope::from(BarcodeScanCompleted {
            request_id: 3,
            value: Some("0123456789012".to_string()),
            format: Some(BarcodeFormat::Ean13),
            cancelled: false,
            error: None,
        }),
        BridgeNativeEnvelope::from(PushTokenReceived {
            token: "fcm-token".to_string(),
        }),
        BridgeNativeEnvelope::from(PushMessageReceived {
            title: None,
            body: Some("Ping".to_string()),
            payload_json: "{}".to_string(),
        }),
    ];
    for envelope in &native_envelopes {
        let json = String::try_from(envelope).expect("serialize native envelope");
        let decoded = BridgeNativeEnvelope::try_from(json.as_str()).expect("parse native envelope");
        assert_eq!(&decoded, envelope);
    }

    let bad_version = BridgeNativeEnvelope {
        version: 99,
        event: BridgeNativeEvent::PushTokenReceived {
            token: "x".to_string(),
        },
    };
    assert_eq!(
        String::try_from(&bad_version),
        Err(BridgeWireError::UnsupportedVersion {
            expected: BRIDGE_PROTOCOL_VERSION,
            actual: 99,
        })
    );
    assert_eq!(
        BridgeNativeEnvelope::try_from(
            "{\"version\":2,\"event\":{\"type\":\"push_token_received\",\"token\":\"x\"}}"
        ),
        Err(BridgeWireError::UnsupportedVersion {
            expected: BRIDGE_PROTOCOL_VERSION,
            actual: 2,
        })
    );
    assert!(matches!(
        BridgeHostEnvelope::try_from("{not-json}"),
        Err(BridgeWireError::InvalidJson(_))
    ));

    let mut app = test_app(BridgeBackend::Native);
    app.world_mut().write_message(BridgeNativeJson {
        json: "{broken".to_string(),
    });
    app.update();
    assert_eq!(app.world().resource::<ObservedWireErrors>().0.len(), 1);
}
