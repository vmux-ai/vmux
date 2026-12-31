use bevy_ecs::prelude::SystemSet;

pub use vmux_ecs::input::{
    BypassKeymap, CommandCaller, ConsumesNativeKey, NativeKey, NativeKeyCapture, NativeKeyInput,
    PassesNativeKey,
};

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKeyClaimSet;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKeyInputSet;
