use std::error::Error;
use std::fmt;

use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use super::device::{
    AppLifecycleState, NetworkReachability, PermissionKind, PermissionStatus, ScreenOrientation,
    SystemBarsStyle,
};
use super::model::{
    BRIDGE_PROTOCOL_VERSION, BarcodeFormat, BarcodeScanCompleted, BarcodeScanRequest,
    BiometricAuthCompleted, BiometricAvailabilityUpdated, BiometricKind, HapticStyle,
    PushMessageReceived, PushTokenReceived, RegisterPushRequest, RequestBiometricAuthRequest,
    SafeAreaInsetsUpdated, ShareContentCompleted, ShareContentRequest, TriggerHapticRequest,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BridgeWireError {
    InvalidJson(String),
    UnsupportedVersion { expected: u32, actual: u32 },
}

impl fmt::Display for BridgeWireError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidJson(message) => write!(formatter, "invalid bridge JSON: {message}"),
            Self::UnsupportedVersion { expected, actual } => write!(
                formatter,
                "unsupported bridge protocol version {actual} (expected {expected})"
            ),
        }
    }
}

impl Error for BridgeWireError {}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeNativeJson {
    pub json: String,
}

#[derive(Message, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BridgeHostEnvelope {
    pub version: u32,
    pub command: BridgeHostCommand,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BridgeHostCommand {
    TriggerHaptic {
        style: HapticStyle,
    },
    RequestBiometricAuth {
        request_id: u64,
        reason: String,
        allow_device_credential: bool,
    },
    ShareContent {
        request_id: u64,
        title: Option<String>,
        text: Option<String>,
        url: Option<String>,
    },
    ScanBarcode {
        request_id: u64,
        formats: Vec<BarcodeFormat>,
    },
    RegisterPush,
    RequestPermission {
        request_id: u64,
        kind: PermissionKind,
    },
    OpenAppSettings {
        request_id: u64,
    },
    UpdateSystemBars {
        style: SystemBarsStyle,
        translucent: bool,
    },
    LockOrientation {
        orientation: ScreenOrientation,
    },
    SetKeepAwake {
        enabled: bool,
    },
}

#[derive(Message, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct BridgeNativeEnvelope {
    pub version: u32,
    pub event: BridgeNativeEvent,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum BridgeNativeEvent {
    SafeAreaInsetsUpdated {
        top: f32,
        right: f32,
        bottom: f32,
        left: f32,
    },
    BiometricAvailabilityUpdated {
        kind: BiometricKind,
        enrolled: bool,
        device_credential_available: bool,
    },
    BiometricAuthCompleted {
        request_id: u64,
        authenticated: bool,
        error: Option<String>,
    },
    ShareContentCompleted {
        request_id: u64,
        completed: bool,
        error: Option<String>,
    },
    BarcodeScanCompleted {
        request_id: u64,
        value: Option<String>,
        format: Option<BarcodeFormat>,
        cancelled: bool,
        error: Option<String>,
    },
    PushTokenReceived {
        token: String,
    },
    PushMessageReceived {
        title: Option<String>,
        body: Option<String>,
        payload_json: String,
    },
    PermissionStatusChanged {
        request_id: Option<u64>,
        kind: PermissionKind,
        status: PermissionStatus,
    },
    KeyboardMetricsChanged {
        visible: bool,
        height: f32,
        animation_duration_ms: u32,
    },
    AppLifecycleChanged {
        state: AppLifecycleState,
    },
    NetworkReachabilityChanged {
        reachability: NetworkReachability,
    },
}

impl TryFrom<&str> for BridgeHostEnvelope {
    type Error = BridgeWireError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let envelope: Self = serde_json::from_str(raw)
            .map_err(|error| BridgeWireError::InvalidJson(error.to_string()))?;
        if envelope.version != BRIDGE_PROTOCOL_VERSION {
            return Err(BridgeWireError::UnsupportedVersion {
                expected: BRIDGE_PROTOCOL_VERSION,
                actual: envelope.version,
            });
        }
        Ok(envelope)
    }
}

impl TryFrom<&BridgeHostEnvelope> for String {
    type Error = BridgeWireError;

    fn try_from(envelope: &BridgeHostEnvelope) -> Result<Self, Self::Error> {
        if envelope.version != BRIDGE_PROTOCOL_VERSION {
            return Err(BridgeWireError::UnsupportedVersion {
                expected: BRIDGE_PROTOCOL_VERSION,
                actual: envelope.version,
            });
        }
        serde_json::to_string(envelope)
            .map_err(|error| BridgeWireError::InvalidJson(error.to_string()))
    }
}

impl TryFrom<&str> for BridgeNativeEnvelope {
    type Error = BridgeWireError;

    fn try_from(raw: &str) -> Result<Self, Self::Error> {
        let envelope: Self = serde_json::from_str(raw)
            .map_err(|error| BridgeWireError::InvalidJson(error.to_string()))?;
        if envelope.version != BRIDGE_PROTOCOL_VERSION {
            return Err(BridgeWireError::UnsupportedVersion {
                expected: BRIDGE_PROTOCOL_VERSION,
                actual: envelope.version,
            });
        }
        Ok(envelope)
    }
}

impl TryFrom<&BridgeNativeEnvelope> for String {
    type Error = BridgeWireError;

    fn try_from(envelope: &BridgeNativeEnvelope) -> Result<Self, Self::Error> {
        if envelope.version != BRIDGE_PROTOCOL_VERSION {
            return Err(BridgeWireError::UnsupportedVersion {
                expected: BRIDGE_PROTOCOL_VERSION,
                actual: envelope.version,
            });
        }
        serde_json::to_string(envelope)
            .map_err(|error| BridgeWireError::InvalidJson(error.to_string()))
    }
}

impl From<&TriggerHapticRequest> for BridgeHostEnvelope {
    fn from(request: &TriggerHapticRequest) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::TriggerHaptic {
                style: request.style,
            },
        }
    }
}

impl From<&RequestBiometricAuthRequest> for BridgeHostEnvelope {
    fn from(request: &RequestBiometricAuthRequest) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::RequestBiometricAuth {
                request_id: request.request_id,
                reason: request.reason.clone(),
                allow_device_credential: request.allow_device_credential,
            },
        }
    }
}

impl From<&ShareContentRequest> for BridgeHostEnvelope {
    fn from(request: &ShareContentRequest) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::ShareContent {
                request_id: request.request_id,
                title: request.title.clone(),
                text: request.text.clone(),
                url: request.url.clone(),
            },
        }
    }
}

impl From<&BarcodeScanRequest> for BridgeHostEnvelope {
    fn from(request: &BarcodeScanRequest) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::ScanBarcode {
                request_id: request.request_id,
                formats: request.formats.clone(),
            },
        }
    }
}

impl From<&RegisterPushRequest> for BridgeHostEnvelope {
    fn from(_: &RegisterPushRequest) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::RegisterPush,
        }
    }
}

impl From<SafeAreaInsetsUpdated> for BridgeNativeEnvelope {
    fn from(updated: SafeAreaInsetsUpdated) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            event: BridgeNativeEvent::SafeAreaInsetsUpdated {
                top: updated.insets.top,
                right: updated.insets.right,
                bottom: updated.insets.bottom,
                left: updated.insets.left,
            },
        }
    }
}

impl From<BiometricAvailabilityUpdated> for BridgeNativeEnvelope {
    fn from(updated: BiometricAvailabilityUpdated) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            event: BridgeNativeEvent::BiometricAvailabilityUpdated {
                kind: updated.availability.kind,
                enrolled: updated.availability.enrolled,
                device_credential_available: updated.availability.device_credential_available,
            },
        }
    }
}

impl From<BiometricAuthCompleted> for BridgeNativeEnvelope {
    fn from(completed: BiometricAuthCompleted) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            event: BridgeNativeEvent::BiometricAuthCompleted {
                request_id: completed.request_id,
                authenticated: completed.authenticated,
                error: completed.error,
            },
        }
    }
}

impl From<ShareContentCompleted> for BridgeNativeEnvelope {
    fn from(completed: ShareContentCompleted) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            event: BridgeNativeEvent::ShareContentCompleted {
                request_id: completed.request_id,
                completed: completed.completed,
                error: completed.error,
            },
        }
    }
}

impl From<BarcodeScanCompleted> for BridgeNativeEnvelope {
    fn from(completed: BarcodeScanCompleted) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            event: BridgeNativeEvent::BarcodeScanCompleted {
                request_id: completed.request_id,
                value: completed.value,
                format: completed.format,
                cancelled: completed.cancelled,
                error: completed.error,
            },
        }
    }
}

impl From<PushTokenReceived> for BridgeNativeEnvelope {
    fn from(received: PushTokenReceived) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            event: BridgeNativeEvent::PushTokenReceived {
                token: received.token,
            },
        }
    }
}

impl From<PushMessageReceived> for BridgeNativeEnvelope {
    fn from(received: PushMessageReceived) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            event: BridgeNativeEvent::PushMessageReceived {
                title: received.title,
                body: received.body,
                payload_json: received.payload_json,
            },
        }
    }
}
