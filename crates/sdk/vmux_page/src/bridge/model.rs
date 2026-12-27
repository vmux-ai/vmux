use std::collections::VecDeque;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};
use vmux_ecs::channel::ChannelSender;

use super::device::PermissionStatusChanged;
use super::wire::{BridgeHostEnvelope, BridgeNativeEnvelope};

pub const BRIDGE_PROTOCOL_VERSION: u32 = 1;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SafeAreaInsets {
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
    pub left: f32,
}

#[derive(Message, Event, Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SafeAreaInsetsUpdated {
    pub insets: SafeAreaInsets,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HapticStyle {
    #[default]
    Light,
    Medium,
    Heavy,
    Selection,
    Success,
    Warning,
    Error,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TriggerHapticRequest {
    pub style: HapticStyle,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BiometricKind {
    #[default]
    None,
    FaceId,
    TouchId,
    Fingerprint,
    DeviceCredential,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BiometricAvailability {
    pub kind: BiometricKind,
    pub enrolled: bool,
    pub device_credential_available: bool,
}

#[derive(
    Message, Event, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
pub struct BiometricAvailabilityUpdated {
    pub availability: BiometricAvailability,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct RequestBiometricAuthRequest {
    pub request_id: u64,
    pub reason: String,
    pub allow_device_credential: bool,
}

#[derive(Message, Event, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BiometricAuthCompleted {
    pub request_id: u64,
    pub authenticated: bool,
    pub error: Option<String>,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareContentRequest {
    pub request_id: u64,
    pub title: Option<String>,
    pub text: Option<String>,
    pub url: Option<String>,
}

#[derive(Message, Event, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareContentCompleted {
    pub request_id: u64,
    pub completed: bool,
    pub error: Option<String>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BarcodeFormat {
    #[default]
    Qr,
    Ean13,
    Code128,
    Pdf417,
}

#[derive(Message, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarcodeScanRequest {
    pub request_id: u64,
    pub formats: Vec<BarcodeFormat>,
}

#[derive(Message, Event, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarcodeScanCompleted {
    pub request_id: u64,
    pub value: Option<String>,
    pub format: Option<BarcodeFormat>,
    pub cancelled: bool,
    pub error: Option<String>,
}

#[derive(Component, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushRegistrationState {
    pub token: Option<String>,
    pub authorized: bool,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct RegisterPushRequest;

#[derive(Message, Event, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushTokenReceived {
    pub token: String,
}

#[derive(Message, Event, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct PushMessageReceived {
    pub title: Option<String>,
    pub body: Option<String>,
    pub payload_json: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BridgeOperationKind {
    BiometricAuth,
    ShareContent,
    BarcodeScan,
    PermissionRequest,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BridgeOperationPhase {
    Pending,
    Completed,
    Failed,
}

#[derive(Component, Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct BridgeOperation {
    pub request_id: u64,
    pub kind: BridgeOperationKind,
    pub phase: BridgeOperationPhase,
}

#[derive(Resource, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BridgeBackend {
    #[default]
    Native,
    Scripted,
    Recorded,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeRecorder {
    pub commands: Vec<BridgeHostEnvelope>,
    pub haptics: Vec<TriggerHapticRequest>,
}

#[derive(Resource, Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct BridgeScript {
    pub biometric_responses: VecDeque<BiometricAuthCompleted>,
    pub share_responses: VecDeque<ShareContentCompleted>,
    pub barcode_responses: VecDeque<BarcodeScanCompleted>,
    pub push_tokens: VecDeque<PushTokenReceived>,
    pub permission_responses: VecDeque<PermissionStatusChanged>,
    pub queued_envelopes: VecDeque<BridgeNativeEnvelope>,
}

#[derive(Resource, Clone)]
pub struct BridgeOutboundChannel(pub ChannelSender<String>);

#[derive(Message, Event, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeWireErrorOccurred {
    pub raw: String,
    pub error: String,
}

impl From<SafeAreaInsets> for SafeAreaInsetsUpdated {
    fn from(insets: SafeAreaInsets) -> Self {
        Self { insets }
    }
}

impl From<SafeAreaInsetsUpdated> for SafeAreaInsets {
    fn from(updated: SafeAreaInsetsUpdated) -> Self {
        updated.insets
    }
}

impl From<BiometricAvailability> for BiometricAvailabilityUpdated {
    fn from(availability: BiometricAvailability) -> Self {
        Self { availability }
    }
}

impl From<BiometricAvailabilityUpdated> for BiometricAvailability {
    fn from(updated: BiometricAvailabilityUpdated) -> Self {
        updated.availability
    }
}

impl TryFrom<&RequestBiometricAuthRequest> for RequestBiometricAuthRequest {
    type Error = String;

    fn try_from(request: &RequestBiometricAuthRequest) -> Result<Self, Self::Error> {
        let reason = request.reason.trim();
        if reason.is_empty() {
            return Err("biometric auth reason must not be empty".to_string());
        }
        Ok(Self {
            request_id: request.request_id,
            reason: reason.to_string(),
            allow_device_credential: request.allow_device_credential,
        })
    }
}

impl TryFrom<&ShareContentRequest> for ShareContentRequest {
    type Error = String;

    fn try_from(request: &ShareContentRequest) -> Result<Self, Self::Error> {
        let title = request
            .title
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        let text = request
            .text
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        let url = request
            .url
            .as_deref()
            .map(str::trim)
            .filter(|value| !value.is_empty())
            .map(ToOwned::to_owned);
        if title.is_none() && text.is_none() && url.is_none() {
            return Err("share request requires at least one of title, text, or url".to_string());
        }
        Ok(Self {
            request_id: request.request_id,
            title,
            text,
            url,
        })
    }
}

impl TryFrom<&BarcodeScanRequest> for BarcodeScanRequest {
    type Error = String;

    fn try_from(request: &BarcodeScanRequest) -> Result<Self, Self::Error> {
        if request.formats.is_empty() {
            return Err("barcode scan requires at least one format".to_string());
        }
        let mut formats = Vec::with_capacity(request.formats.len());
        for format in &request.formats {
            if !formats.contains(format) {
                formats.push(*format);
            }
        }
        Ok(Self {
            request_id: request.request_id,
            formats,
        })
    }
}
