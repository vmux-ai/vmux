use bevy_ecs::prelude::*;
pub use vmux_ecs::input::{
    PointerButtons, PointerCapture, PointerClaim, PointerInput, PointerState, PointerTransition,
    PointerUpdated,
};

#[derive(Component, Default)]
pub struct WindowGesture {
    pub live_resize: bool,
}
