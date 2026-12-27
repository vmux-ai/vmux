use bevy_app::{App, Plugin, PostUpdate, Update};
use bevy_ecs::prelude::*;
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
        .add_plugins((
            device::DevicePlugin,
            dispatch::DispatchPlugin,
            ingest::IngestPlugin,
        ));
        if app
            .world_mut()
            .query_filtered::<Entity, With<SafeAreaInsets>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut()
                .spawn((Name::new("Safe area insets"), SafeAreaInsets::default()));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<BiometricAvailability>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Biometric availability"),
                BiometricAvailability::default(),
            ));
        }
        if app
            .world_mut()
            .query_filtered::<Entity, With<PushRegistrationState>>()
            .iter(app.world())
            .next()
            .is_none()
        {
            app.world_mut().spawn((
                Name::new("Push registration state"),
                PushRegistrationState::default(),
            ));
        }
    }
}
