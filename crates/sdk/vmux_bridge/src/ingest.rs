use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;

use crate::BridgeSet;
use crate::model::{
    BarcodeScanCompleted, BiometricAuthCompleted, BiometricAvailability,
    BiometricAvailabilityUpdated, BridgeBackend, BridgeOperation, BridgeOperationKind,
    BridgeOperationPhase, BridgeScript, BridgeWireErrorOccurred, PushMessageReceived,
    PushRegistrationState, PushTokenReceived, SafeAreaInsets, SafeAreaInsetsUpdated,
    ShareContentCompleted,
};
use crate::wire::{BridgeNativeEnvelope, BridgeNativeEvent, BridgeNativeJson};

pub(crate) struct IngestPlugin;

impl Plugin for IngestPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(
            Update,
            (decode_json, drain_script).in_set(BridgeSet::Decode),
        )
        .add_systems(
            Update,
            (device_events, completion_events).in_set(BridgeSet::Ingest),
        )
        .add_systems(
            Update,
            (
                apply_safe_area,
                apply_biometric_availability,
                apply_push_events,
                complete_biometric_operations,
                complete_share_operations,
                complete_barcode_operations,
            )
                .in_set(BridgeSet::Apply),
        )
        .add_systems(PostUpdate, retire.in_set(BridgeSet::Retire));
    }
}

fn decode_json(
    mut commands: Commands,
    mut raw: MessageReader<BridgeNativeJson>,
    mut envelopes: MessageWriter<BridgeNativeEnvelope>,
    mut errors: MessageWriter<BridgeWireErrorOccurred>,
) {
    for message in raw.read() {
        match BridgeNativeEnvelope::try_from(message.json.as_str()) {
            Ok(envelope) => {
                envelopes.write(envelope);
            }
            Err(error) => {
                let event = BridgeWireErrorOccurred {
                    raw: message.json.clone(),
                    error: error.to_string(),
                };
                errors.write(event.clone());
                commands.trigger(event);
            }
        }
    }
}

fn drain_script(
    backend: Res<BridgeBackend>,
    mut script: ResMut<BridgeScript>,
    mut envelopes: MessageWriter<BridgeNativeEnvelope>,
) {
    if *backend != BridgeBackend::Scripted {
        return;
    }
    while let Some(envelope) = script.queued_envelopes.pop_front() {
        envelopes.write(envelope);
    }
}

fn device_events(
    mut envelopes: MessageReader<BridgeNativeEnvelope>,
    mut safe_area: MessageWriter<SafeAreaInsetsUpdated>,
    mut biometric_availability: MessageWriter<BiometricAvailabilityUpdated>,
    mut push_token: MessageWriter<PushTokenReceived>,
    mut push_message: MessageWriter<PushMessageReceived>,
) {
    for envelope in envelopes.read() {
        match &envelope.event {
            BridgeNativeEvent::SafeAreaInsetsUpdated {
                top,
                right,
                bottom,
                left,
            } => {
                safe_area.write(SafeAreaInsetsUpdated {
                    insets: SafeAreaInsets {
                        top: *top,
                        right: *right,
                        bottom: *bottom,
                        left: *left,
                    },
                });
            }
            BridgeNativeEvent::BiometricAvailabilityUpdated {
                kind,
                enrolled,
                device_credential_available,
            } => {
                biometric_availability.write(BiometricAvailabilityUpdated {
                    availability: BiometricAvailability {
                        kind: *kind,
                        enrolled: *enrolled,
                        device_credential_available: *device_credential_available,
                    },
                });
            }
            BridgeNativeEvent::PushTokenReceived { token } => {
                push_token.write(PushTokenReceived {
                    token: token.clone(),
                });
            }
            BridgeNativeEvent::PushMessageReceived {
                title,
                body,
                payload_json,
            } => {
                push_message.write(PushMessageReceived {
                    title: title.clone(),
                    body: body.clone(),
                    payload_json: payload_json.clone(),
                });
            }
            BridgeNativeEvent::BiometricAuthCompleted { .. }
            | BridgeNativeEvent::ShareContentCompleted { .. }
            | BridgeNativeEvent::BarcodeScanCompleted { .. } => {}
        }
    }
}

fn completion_events(
    mut envelopes: MessageReader<BridgeNativeEnvelope>,
    mut biometric: MessageWriter<BiometricAuthCompleted>,
    mut share: MessageWriter<ShareContentCompleted>,
    mut barcode: MessageWriter<BarcodeScanCompleted>,
) {
    for envelope in envelopes.read() {
        match &envelope.event {
            BridgeNativeEvent::BiometricAuthCompleted {
                request_id,
                authenticated,
                error,
            } => {
                biometric.write(BiometricAuthCompleted {
                    request_id: *request_id,
                    authenticated: *authenticated,
                    error: error.clone(),
                });
            }
            BridgeNativeEvent::ShareContentCompleted {
                request_id,
                completed,
                error,
            } => {
                share.write(ShareContentCompleted {
                    request_id: *request_id,
                    completed: *completed,
                    error: error.clone(),
                });
            }
            BridgeNativeEvent::BarcodeScanCompleted {
                request_id,
                value,
                format,
                cancelled,
                error,
            } => {
                barcode.write(BarcodeScanCompleted {
                    request_id: *request_id,
                    value: value.clone(),
                    format: *format,
                    cancelled: *cancelled,
                    error: error.clone(),
                });
            }
            BridgeNativeEvent::SafeAreaInsetsUpdated { .. }
            | BridgeNativeEvent::BiometricAvailabilityUpdated { .. }
            | BridgeNativeEvent::PushTokenReceived { .. }
            | BridgeNativeEvent::PushMessageReceived { .. } => {}
        }
    }
}

fn apply_safe_area(
    mut commands: Commands,
    mut updates: MessageReader<SafeAreaInsetsUpdated>,
    mut insets: Single<&mut SafeAreaInsets>,
) {
    for update in updates.read() {
        **insets = update.insets;
        commands.trigger(*update);
    }
}

fn apply_biometric_availability(
    mut commands: Commands,
    mut updates: MessageReader<BiometricAvailabilityUpdated>,
    mut availability: Single<&mut BiometricAvailability>,
) {
    for update in updates.read() {
        **availability = update.availability;
        commands.trigger(*update);
    }
}

fn apply_push_events(
    mut commands: Commands,
    mut tokens: MessageReader<PushTokenReceived>,
    mut messages: MessageReader<PushMessageReceived>,
    mut state: Single<&mut PushRegistrationState>,
) {
    for token in tokens.read() {
        state.token = Some(token.token.clone());
        state.authorized = true;
        commands.trigger(token.clone());
    }
    for message in messages.read() {
        commands.trigger(message.clone());
    }
}

fn complete_biometric_operations(
    mut commands: Commands,
    mut completed: MessageReader<BiometricAuthCompleted>,
    mut operations: Query<&mut BridgeOperation>,
) {
    for event in completed.read() {
        for mut op in &mut operations {
            if op.kind == BridgeOperationKind::BiometricAuth
                && op.request_id == event.request_id
                && op.phase == BridgeOperationPhase::Pending
            {
                op.phase = if event.error.is_some() {
                    BridgeOperationPhase::Failed
                } else {
                    BridgeOperationPhase::Completed
                };
            }
        }
        commands.trigger(event.clone());
    }
}

fn complete_share_operations(
    mut commands: Commands,
    mut completed: MessageReader<ShareContentCompleted>,
    mut operations: Query<&mut BridgeOperation>,
) {
    for event in completed.read() {
        for mut op in &mut operations {
            if op.kind == BridgeOperationKind::ShareContent
                && op.request_id == event.request_id
                && op.phase == BridgeOperationPhase::Pending
            {
                op.phase = if event.error.is_some() {
                    BridgeOperationPhase::Failed
                } else {
                    BridgeOperationPhase::Completed
                };
            }
        }
        commands.trigger(event.clone());
    }
}

fn complete_barcode_operations(
    mut commands: Commands,
    mut completed: MessageReader<BarcodeScanCompleted>,
    mut operations: Query<&mut BridgeOperation>,
) {
    for event in completed.read() {
        for mut op in &mut operations {
            if op.kind == BridgeOperationKind::BarcodeScan
                && op.request_id == event.request_id
                && op.phase == BridgeOperationPhase::Pending
            {
                op.phase = if event.error.is_some() {
                    BridgeOperationPhase::Failed
                } else {
                    BridgeOperationPhase::Completed
                };
            }
        }
        commands.trigger(event.clone());
    }
}

fn retire(mut commands: Commands, operations: Query<(Entity, &BridgeOperation)>) {
    for (entity, op) in &operations {
        if matches!(
            op.phase,
            BridgeOperationPhase::Completed | BridgeOperationPhase::Failed
        ) {
            commands.entity(entity).despawn();
        }
    }
}
