pub use vmux_ecs::input::{
    ConsumesNativeKey, NativeKey, NativeKeyCapture, NativeKeyInput, PassesNativeKey,
};

#[derive(bevy_ecs::prelude::SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKeyClaimSet;

#[derive(bevy_ecs::prelude::SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKeyInputSet;
