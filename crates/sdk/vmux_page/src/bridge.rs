use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
use bevy_ecs::system::Command;
use vmux_ecs::channel::AsyncChannelPlugin;

pub use device::{
    AppLifecycleChanged, AppLifecycleState, DevicePermission, KeepAwake, KeepAwakeChanged,
    KeyboardMetricsChanged, NetworkReachability, NetworkReachabilityChanged,
    OpenAppSettingsRequested, OrientationLockRequested, PermissionKind, PermissionRequested,
    PermissionStatus, PermissionStatusChanged, ScreenOrientation, SoftKeyboardMetrics,
    SystemBarsStyle, SystemBarsUpdated,
};
pub use model::{
    BRIDGE_PROTOCOL_VERSION, BarcodeFormat, BarcodeScanCompleted, BarcodeScanRequest,
    BiometricAuthCompleted, BiometricAvailability, BiometricAvailabilityUpdated, BiometricKind,
    BridgeBackend, BridgeOperation, BridgeOperationKind, BridgeOperationPhase,
    BridgeOutboundChannel, BridgeRecorder, BridgeScript, BridgeWireErrorOccurred, HapticStyle,
    PushMessageReceived, PushRegistrationState, PushTokenReceived, RegisterPushRequest,
    RequestBiometricAuthRequest, SafeAreaInsets, SafeAreaInsetsUpdated, ShareContentCompleted,
    ShareContentRequest, TriggerHapticRequest,
};
pub use wire::{
    BridgeHostCommand, BridgeHostEnvelope, BridgeNativeEnvelope, BridgeNativeEvent,
    BridgeNativeJson, BridgeWireError,
};

mod device;
mod dispatch;
mod ingest;
mod model;
mod wire;

pub struct BridgePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BridgeSet {
    Decode,
    Dispatch,
    Transport,
    Ingest,
    Apply,
    Retire,
}

impl Plugin for BridgePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            vmux_ecs::PipelinePlugin,
            AsyncChannelPlugin::message::<BridgeNativeEnvelope>(),
            AsyncChannelPlugin::message::<BridgeNativeJson>(),
        ))
        .init_resource::<BridgeBackend>()
        .init_resource::<BridgeRecorder>()
        .init_resource::<BridgeScript>()
        .add_message::<SafeAreaInsetsUpdated>()
        .add_message::<TriggerHapticRequest>()
        .add_message::<BiometricAvailabilityUpdated>()
        .add_message::<RequestBiometricAuthRequest>()
        .add_message::<BiometricAuthCompleted>()
        .add_message::<ShareContentRequest>()
        .add_message::<ShareContentCompleted>()
        .add_message::<BarcodeScanRequest>()
        .add_message::<BarcodeScanCompleted>()
        .add_message::<RegisterPushRequest>()
        .add_message::<PushTokenReceived>()
        .add_message::<PushMessageReceived>()
        .add_message::<BridgeHostEnvelope>()
        .add_message::<BridgeWireErrorOccurred>()
        .add_message::<PermissionRequested>()
        .add_message::<PermissionStatusChanged>()
        .add_message::<OpenAppSettingsRequested>()
        .add_message::<KeyboardMetricsChanged>()
        .add_message::<AppLifecycleChanged>()
        .add_message::<NetworkReachabilityChanged>()
        .add_message::<SystemBarsUpdated>()
        .add_message::<OrientationLockRequested>()
        .add_message::<KeepAwakeChanged>()
        .configure_sets(
            Update,
            (
                BridgeSet::Decode,
                BridgeSet::Dispatch,
                BridgeSet::Transport,
                BridgeSet::Ingest,
                BridgeSet::Apply,
            )
                .chain()
                .in_set(vmux_ecs::DomainSet::Domain),
        )
        .configure_sets(
            PostUpdate,
            BridgeSet::Retire.in_set(vmux_ecs::PresentSet::Present),
        )
        .add_plugins((dispatch::DispatchPlugin, ingest::IngestPlugin));
        SeedDeviceState.apply(app.world_mut());
        let world = app.world_mut();
        if world
            .query_filtered::<Entity, With<SafeAreaInsets>>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Safe area insets"), SafeAreaInsets::default()));
        }
        if world
            .query_filtered::<Entity, With<BiometricAvailability>>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Biometric availability"),
                BiometricAvailability::default(),
            ));
        }
        if world
            .query_filtered::<Entity, With<PushRegistrationState>>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((
                Name::new("Push registration state"),
                PushRegistrationState::default(),
            ));
        }
    }
}

struct SeedDeviceState;

impl Command for SeedDeviceState {
    type Out = ();

    fn apply(self, world: &mut World) {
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
                .any(|permission| permission.kind == kind)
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
