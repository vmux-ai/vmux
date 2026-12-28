use std::collections::HashSet;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;

use super::BridgeSet;
use super::device::{
    KeepAwakeChanged, OpenAppSettingsRequested, OrientationLockRequested, PermissionRequested,
    SystemBarsUpdated,
};
use super::model::{
    BarcodeScanCompleted, BarcodeScanRequest, BiometricAuthCompleted, BridgeBackend,
    BridgeOperation, BridgeOperationKind, BridgeOperationPhase, BridgeOutboundChannel,
    BridgeRecorder, BridgeScript, RegisterPushRequest, RequestBiometricAuthRequest,
    ShareContentCompleted, ShareContentRequest, TriggerHapticRequest,
};
use super::wire::{BridgeHostEnvelope, BridgeNativeEnvelope};

pub(super) struct DispatchPlugin;

impl Plugin for DispatchPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (
                haptics,
                biometrics,
                share,
                barcode,
                push,
                permissions,
                app_settings,
                bars,
                orientation_and_keep_awake,
            )
                .in_set(BridgeSet::Dispatch),
        )
        .add_systems(Update, flush_outbound.in_set(BridgeSet::Transport));
    }
}

fn haptics(
    mut requests: MessageReader<TriggerHapticRequest>,
    backend: Res<BridgeBackend>,
    mut recorder: ResMut<BridgeRecorder>,
    mut outbound: MessageWriter<BridgeHostEnvelope>,
) {
    for request in requests.read() {
        if matches!(*backend, BridgeBackend::Recorded | BridgeBackend::Scripted) {
            recorder.haptics.push(*request);
        }
        outbound.write(BridgeHostEnvelope::from(request));
    }
}

fn biometrics(
    mut commands: Commands,
    mut requests: MessageReader<RequestBiometricAuthRequest>,
    active: Query<&BridgeOperation>,
    backend: Res<BridgeBackend>,
    mut script: ResMut<BridgeScript>,
    mut outbound: MessageWriter<BridgeHostEnvelope>,
    mut native: MessageWriter<BridgeNativeEnvelope>,
) {
    let mut active_ids = HashSet::new();
    for op in &active {
        if op.kind == BridgeOperationKind::BiometricAuth
            && op.phase == BridgeOperationPhase::Pending
        {
            active_ids.insert(op.request_id);
        }
    }
    for request in requests.read() {
        if active_ids.contains(&request.request_id) {
            native.write(BridgeNativeEnvelope::from(BiometricAuthCompleted {
                request_id: request.request_id,
                authenticated: false,
                error: Some("duplicate active biometric auth request_id".to_string()),
            }));
            continue;
        }
        match RequestBiometricAuthRequest::try_from(request) {
            Ok(validated) => {
                active_ids.insert(validated.request_id);
                outbound.write(BridgeHostEnvelope::from(&validated));
                commands.spawn(BridgeOperation {
                    request_id: validated.request_id,
                    kind: BridgeOperationKind::BiometricAuth,
                    phase: BridgeOperationPhase::Pending,
                });
                if *backend == BridgeBackend::Scripted
                    && let Some(mut response) = script.biometric_responses.pop_front()
                {
                    if response.request_id == 0 {
                        response.request_id = validated.request_id;
                    }
                    native.write(BridgeNativeEnvelope::from(response));
                }
            }
            Err(error) => {
                native.write(BridgeNativeEnvelope::from(BiometricAuthCompleted {
                    request_id: request.request_id,
                    authenticated: false,
                    error: Some(error),
                }));
            }
        }
    }
}

fn share(
    mut commands: Commands,
    mut requests: MessageReader<ShareContentRequest>,
    active: Query<&BridgeOperation>,
    backend: Res<BridgeBackend>,
    mut script: ResMut<BridgeScript>,
    mut outbound: MessageWriter<BridgeHostEnvelope>,
    mut native: MessageWriter<BridgeNativeEnvelope>,
) {
    let mut active_ids = HashSet::new();
    for op in &active {
        if op.kind == BridgeOperationKind::ShareContent && op.phase == BridgeOperationPhase::Pending
        {
            active_ids.insert(op.request_id);
        }
    }
    for request in requests.read() {
        if active_ids.contains(&request.request_id) {
            native.write(BridgeNativeEnvelope::from(ShareContentCompleted {
                request_id: request.request_id,
                completed: false,
                error: Some("duplicate active share request_id".to_string()),
            }));
            continue;
        }
        match ShareContentRequest::try_from(request) {
            Ok(validated) => {
                active_ids.insert(validated.request_id);
                outbound.write(BridgeHostEnvelope::from(&validated));
                commands.spawn(BridgeOperation {
                    request_id: validated.request_id,
                    kind: BridgeOperationKind::ShareContent,
                    phase: BridgeOperationPhase::Pending,
                });
                if *backend == BridgeBackend::Scripted
                    && let Some(mut response) = script.share_responses.pop_front()
                {
                    if response.request_id == 0 {
                        response.request_id = validated.request_id;
                    }
                    native.write(BridgeNativeEnvelope::from(response));
                }
            }
            Err(error) => {
                native.write(BridgeNativeEnvelope::from(ShareContentCompleted {
                    request_id: request.request_id,
                    completed: false,
                    error: Some(error),
                }));
            }
        }
    }
}

fn barcode(
    mut commands: Commands,
    mut requests: MessageReader<BarcodeScanRequest>,
    active: Query<&BridgeOperation>,
    backend: Res<BridgeBackend>,
    mut script: ResMut<BridgeScript>,
    mut outbound: MessageWriter<BridgeHostEnvelope>,
    mut native: MessageWriter<BridgeNativeEnvelope>,
) {
    let mut active_ids = HashSet::new();
    for op in &active {
        if op.kind == BridgeOperationKind::BarcodeScan && op.phase == BridgeOperationPhase::Pending
        {
            active_ids.insert(op.request_id);
        }
    }
    for request in requests.read() {
        if active_ids.contains(&request.request_id) {
            native.write(BridgeNativeEnvelope::from(BarcodeScanCompleted {
                request_id: request.request_id,
                value: None,
                format: None,
                cancelled: false,
                error: Some("duplicate active barcode scan request_id".to_string()),
            }));
            continue;
        }
        match BarcodeScanRequest::try_from(request) {
            Ok(validated) => {
                active_ids.insert(validated.request_id);
                outbound.write(BridgeHostEnvelope::from(&validated));
                commands.spawn(BridgeOperation {
                    request_id: validated.request_id,
                    kind: BridgeOperationKind::BarcodeScan,
                    phase: BridgeOperationPhase::Pending,
                });
                if *backend == BridgeBackend::Scripted
                    && let Some(mut response) = script.barcode_responses.pop_front()
                {
                    if response.request_id == 0 {
                        response.request_id = validated.request_id;
                    }
                    native.write(BridgeNativeEnvelope::from(response));
                }
            }
            Err(error) => {
                native.write(BridgeNativeEnvelope::from(BarcodeScanCompleted {
                    request_id: request.request_id,
                    value: None,
                    format: None,
                    cancelled: false,
                    error: Some(error),
                }));
            }
        }
    }
}

fn push(
    mut requests: MessageReader<RegisterPushRequest>,
    backend: Res<BridgeBackend>,
    mut script: ResMut<BridgeScript>,
    mut outbound: MessageWriter<BridgeHostEnvelope>,
    mut native: MessageWriter<BridgeNativeEnvelope>,
) {
    for request in requests.read() {
        outbound.write(BridgeHostEnvelope::from(request));
        if *backend == BridgeBackend::Scripted
            && let Some(token) = script.push_tokens.pop_front()
        {
            native.write(BridgeNativeEnvelope::from(token));
        }
    }
}

fn permissions(
    mut commands: Commands,
    mut requests: MessageReader<PermissionRequested>,
    active: Query<&BridgeOperation>,
    backend: Res<BridgeBackend>,
    mut script: ResMut<BridgeScript>,
    mut outbound: MessageWriter<BridgeHostEnvelope>,
    mut native: MessageWriter<BridgeNativeEnvelope>,
) {
    let mut active_ids = HashSet::new();
    for op in &active {
        if op.kind == BridgeOperationKind::PermissionRequest
            && op.phase == BridgeOperationPhase::Pending
        {
            active_ids.insert(op.request_id);
        }
    }
    for request in requests.read() {
        if active_ids.contains(&request.request_id) {
            continue;
        }
        active_ids.insert(request.request_id);
        outbound.write(BridgeHostEnvelope::from(request));
        commands.spawn(BridgeOperation {
            request_id: request.request_id,
            kind: BridgeOperationKind::PermissionRequest,
            phase: BridgeOperationPhase::Pending,
        });
        if *backend == BridgeBackend::Scripted
            && let Some(mut response) = script.permission_responses.pop_front()
        {
            if matches!(response.request_id, None | Some(0)) {
                response.request_id = Some(request.request_id);
            }
            native.write(BridgeNativeEnvelope::from(response));
        }
    }
}

fn app_settings(
    mut requests: MessageReader<OpenAppSettingsRequested>,
    mut outbound: MessageWriter<BridgeHostEnvelope>,
) {
    for request in requests.read() {
        outbound.write(BridgeHostEnvelope::from(request));
    }
}

fn bars(
    mut updates: MessageReader<SystemBarsUpdated>,
    mut outbound: MessageWriter<BridgeHostEnvelope>,
) {
    for update in updates.read() {
        outbound.write(BridgeHostEnvelope::from(update));
    }
}

fn orientation_and_keep_awake(
    mut orientations: MessageReader<OrientationLockRequested>,
    mut keep_awakes: MessageReader<KeepAwakeChanged>,
    mut outbound: MessageWriter<BridgeHostEnvelope>,
) {
    for request in orientations.read() {
        outbound.write(BridgeHostEnvelope::from(request));
    }
    for changed in keep_awakes.read() {
        outbound.write(BridgeHostEnvelope::from(changed));
    }
}

fn flush_outbound(
    mut outbound: MessageReader<BridgeHostEnvelope>,
    backend: Res<BridgeBackend>,
    mut recorder: ResMut<BridgeRecorder>,
    channel: Option<Res<BridgeOutboundChannel>>,
) {
    for envelope in outbound.read() {
        match *backend {
            BridgeBackend::Native => {
                if let Some(channel) = channel.as_ref()
                    && let Ok(encoded) = String::try_from(envelope)
                {
                    let _ = channel.0.send(encoded);
                }
            }
            BridgeBackend::Scripted | BridgeBackend::Recorded => {
                recorder.commands.push(envelope.clone());
            }
        }
    }
}
