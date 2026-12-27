use bevy_app::{App, Plugin};
use bevy_ecs::prelude::*;
use serde::{Deserialize, Serialize};

use super::model::BRIDGE_PROTOCOL_VERSION;
use super::wire::{BridgeHostCommand, BridgeHostEnvelope, BridgeNativeEnvelope, BridgeNativeEvent};

pub(super) struct DevicePlugin;

impl Plugin for DevicePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<PermissionRequested>()
            .add_message::<PermissionStatusChanged>()
            .add_message::<OpenAppSettingsRequested>()
            .add_message::<KeyboardMetricsChanged>()
            .add_message::<AppLifecycleChanged>()
            .add_message::<NetworkReachabilityChanged>()
            .add_message::<SystemBarsUpdated>()
            .add_message::<OrientationLockRequested>()
            .add_message::<KeepAwakeChanged>();

        let world = app.world_mut();
        for (label, kind) in [
            ("Camera permission", PermissionKind::Camera),
            ("Photos permission", PermissionKind::Photos),
            ("Microphone permission", PermissionKind::Microphone),
            ("Notifications permission", PermissionKind::Notifications),
            ("Location permission", PermissionKind::Location),
        ] {
            if !world
                .query::<&DevicePermission>()
                .iter(world)
                .any(|p| p.kind == kind)
            {
                world.spawn((
                    Name::new(label),
                    DevicePermission {
                        kind,
                        status: PermissionStatus::Unknown,
                    },
                ));
            }
        }
        if world
            .query::<&SoftKeyboardMetrics>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Soft keyboard metrics"),
                SoftKeyboardMetrics::default(),
            ));
        }
        if world
            .query::<&AppLifecycleState>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("App lifecycle state"),
                AppLifecycleState::default(),
            ));
        }
        if world
            .query::<&NetworkReachability>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Network reachability"),
                NetworkReachability::default(),
            ));
        }
        if world
            .query::<&SystemBarsStyle>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("System bars style"), SystemBarsStyle::default()));
        }
        if world
            .query::<&ScreenOrientation>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Screen orientation"),
                ScreenOrientation::default(),
            ));
        }
        if world.query::<&KeepAwake>().iter(world).next().is_none() {
            world.spawn((Name::new("Keep awake"), KeepAwake::default()));
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionKind {
    #[default]
    Camera,
    Photos,
    Microphone,
    Notifications,
    Location,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PermissionStatus {
    #[default]
    Unknown,
    Granted,
    Denied,
    Restricted,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DevicePermission {
    pub kind: PermissionKind,
    pub status: PermissionStatus,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct PermissionRequested {
    pub request_id: u64,
    pub kind: PermissionKind,
}

#[derive(
    Message, Event, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
pub struct PermissionStatusChanged {
    pub request_id: Option<u64>,
    pub kind: PermissionKind,
    pub status: PermissionStatus,
}

#[derive(Message, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct OpenAppSettingsRequested {
    pub request_id: u64,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SoftKeyboardMetrics {
    pub visible: bool,
    pub height: f32,
    pub animation_duration_ms: u32,
}

#[derive(Message, Event, Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct KeyboardMetricsChanged {
    pub metrics: SoftKeyboardMetrics,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppLifecycleState {
    #[default]
    Foreground,
    Inactive,
    Background,
}

#[derive(
    Message, Event, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
pub struct AppLifecycleChanged {
    pub state: AppLifecycleState,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NetworkReachability {
    #[default]
    Unknown,
    Offline,
    Wifi,
    Cellular,
    Ethernet,
}

#[derive(
    Message, Event, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
pub struct NetworkReachabilityChanged {
    pub reachability: NetworkReachability,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SystemBarsStyle {
    #[default]
    Auto,
    Light,
    Dark,
}

#[derive(
    Message, Event, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
pub struct SystemBarsUpdated {
    pub style: SystemBarsStyle,
    pub translucent: bool,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ScreenOrientation {
    #[default]
    Auto,
    Portrait,
    Landscape,
}

#[derive(
    Message, Event, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
pub struct OrientationLockRequested {
    pub orientation: ScreenOrientation,
}

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct KeepAwake {
    pub enabled: bool,
}

#[derive(
    Message, Event, Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize,
)]
pub struct KeepAwakeChanged {
    pub enabled: bool,
}

impl From<SoftKeyboardMetrics> for KeyboardMetricsChanged {
    fn from(metrics: SoftKeyboardMetrics) -> Self {
        Self { metrics }
    }
}

impl From<KeyboardMetricsChanged> for SoftKeyboardMetrics {
    fn from(changed: KeyboardMetricsChanged) -> Self {
        changed.metrics
    }
}

impl From<AppLifecycleState> for AppLifecycleChanged {
    fn from(state: AppLifecycleState) -> Self {
        Self { state }
    }
}

impl From<AppLifecycleChanged> for AppLifecycleState {
    fn from(changed: AppLifecycleChanged) -> Self {
        changed.state
    }
}

impl From<NetworkReachability> for NetworkReachabilityChanged {
    fn from(reachability: NetworkReachability) -> Self {
        Self { reachability }
    }
}

impl From<NetworkReachabilityChanged> for NetworkReachability {
    fn from(changed: NetworkReachabilityChanged) -> Self {
        changed.reachability
    }
}

impl From<ScreenOrientation> for OrientationLockRequested {
    fn from(orientation: ScreenOrientation) -> Self {
        Self { orientation }
    }
}

impl From<OrientationLockRequested> for ScreenOrientation {
    fn from(requested: OrientationLockRequested) -> Self {
        requested.orientation
    }
}

impl From<KeepAwake> for KeepAwakeChanged {
    fn from(keep_awake: KeepAwake) -> Self {
        Self {
            enabled: keep_awake.enabled,
        }
    }
}

impl From<KeepAwakeChanged> for KeepAwake {
    fn from(changed: KeepAwakeChanged) -> Self {
        Self {
            enabled: changed.enabled,
        }
    }
}

impl From<&PermissionRequested> for BridgeHostEnvelope {
    fn from(request: &PermissionRequested) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::RequestPermission {
                request_id: request.request_id,
                kind: request.kind,
            },
        }
    }
}

impl From<&OpenAppSettingsRequested> for BridgeHostEnvelope {
    fn from(request: &OpenAppSettingsRequested) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::OpenAppSettings {
                request_id: request.request_id,
            },
        }
    }
}

impl From<&SystemBarsUpdated> for BridgeHostEnvelope {
    fn from(update: &SystemBarsUpdated) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::UpdateSystemBars {
                style: update.style,
                translucent: update.translucent,
            },
        }
    }
}

impl From<&OrientationLockRequested> for BridgeHostEnvelope {
    fn from(request: &OrientationLockRequested) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::LockOrientation {
                orientation: request.orientation,
            },
        }
    }
}

impl From<&KeepAwakeChanged> for BridgeHostEnvelope {
    fn from(changed: &KeepAwakeChanged) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            command: BridgeHostCommand::SetKeepAwake {
                enabled: changed.enabled,
            },
        }
    }
}

impl From<PermissionStatusChanged> for BridgeNativeEnvelope {
    fn from(changed: PermissionStatusChanged) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            event: BridgeNativeEvent::PermissionStatusChanged {
                request_id: changed.request_id,
                kind: changed.kind,
                status: changed.status,
            },
        }
    }
}

impl From<KeyboardMetricsChanged> for BridgeNativeEnvelope {
    fn from(changed: KeyboardMetricsChanged) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            event: BridgeNativeEvent::KeyboardMetricsChanged {
                visible: changed.metrics.visible,
                height: changed.metrics.height,
                animation_duration_ms: changed.metrics.animation_duration_ms,
            },
        }
    }
}

impl From<AppLifecycleChanged> for BridgeNativeEnvelope {
    fn from(changed: AppLifecycleChanged) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            event: BridgeNativeEvent::AppLifecycleChanged {
                state: changed.state,
            },
        }
    }
}

impl From<NetworkReachabilityChanged> for BridgeNativeEnvelope {
    fn from(changed: NetworkReachabilityChanged) -> Self {
        Self {
            version: BRIDGE_PROTOCOL_VERSION,
            event: BridgeNativeEvent::NetworkReachabilityChanged {
                reachability: changed.reachability,
            },
        }
    }
}
