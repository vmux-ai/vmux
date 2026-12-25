pub use vmux_ecs::input::{
    ConsumesNativeKey, NativeKey, NativeKeyCapture, NativeKeyInput, PassesNativeKey,
};

#[derive(bevy::prelude::SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKeyClaimSet;

#[derive(bevy::prelude::SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKeyInputSet;
