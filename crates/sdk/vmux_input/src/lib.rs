#[cfg(feature = "host")]
use std::sync::atomic::Ordering;

#[cfg(feature = "host")]
use bevy_app::prelude::{App, Plugin, PreUpdate, Startup};
#[cfg(feature = "host")]
use bevy_ecs::prelude::*;
#[cfg(feature = "host")]
use bevy_math::Vec2;
#[cfg(feature = "host")]
use bevy_window::Window;
#[cfg(feature = "host")]
use vmux_api::input::{KeyContextRequest, KeyModifiers, KeyStroke};
#[cfg(feature = "host")]
use vmux_ecs::UiIpcEventPlugin;
#[cfg(feature = "host")]
use vmux_ecs::time::{Clock, Instant};

#[cfg(feature = "host")]
pub use native_key::{
    BypassKeymap, CommandCaller, ConsumesNativeKey, NativeKey, NativeKeyCapture, NativeKeyClaimSet,
    NativeKeyInput, NativeKeyInputSet, PassesNativeKey,
};
#[cfg(feature = "host")]
pub use platform::{DisplayBackend, KeyboardLayout};
#[cfg(feature = "host")]
pub use pointer::{
    PointerButtons, PointerCapture, PointerClaim, PointerInbox, PointerInput, PointerMailbox,
    PointerMailboxUpdate, PointerPosition, PointerSet, PointerState, PointerTransition,
    PointerUpdated, PointerWindow, PointerWindowTracked, WindowGesture,
};
#[cfg(feature = "host")]
pub use vmux_ecs::input::KeyboardContext;
#[cfg(feature = "host")]
pub use wheel::{NativeWheelInput, WheelInbox, WheelInputSet, WheelPhase, WheelQueue, WheelQueued};

#[cfg(feature = "host")]
mod keyboard;
#[cfg(feature = "host")]
mod native_key;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod pointer;
#[cfg(feature = "host")]
mod wheel;

#[cfg(feature = "host")]
pub struct InputPlugin;

#[cfg(feature = "host")]
impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<Environment>()
            .add_message::<NativeWheelInput>()
            .add_plugins((
                pointer::PointerPlugin,
                keyboard::KeyboardPlugin,
                UiIpcEventPlugin::<(KeyStroke, KeyContextRequest)>::default(),
            ))
            .add_systems(Startup, sync_environment)
            .add_systems(PreUpdate, receive_wheel.in_set(WheelInputSet));
        let world = app.world_mut();
        if world.query::<&WheelInbox>().iter(world).next().is_none() {
            world.spawn((Name::new("Wheel inbox"), WheelInbox::default()));
        }
    }
}

#[cfg(feature = "host")]
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct Environment {
    pub layout: KeyboardLayout,
    pub double_click_interval_ms: u32,
    pub primary_modifier_is_super: bool,
    pub modifiers: KeyModifiers,
}

#[cfg(feature = "host")]
fn sync_environment(mut env: ResMut<Environment>) {
    *env = Environment::from(());
}

#[cfg(feature = "host")]
fn receive_wheel(
    If(inbox): If<Single<&WheelInbox>>,
    windows: Query<(), With<Window>>,
    clock: Option<Res<Clock>>,
    mut inputs: MessageWriter<NativeWheelInput>,
) {
    let mut pending = inbox.queue.receiver.drain();
    let lost = inbox.queue.lost.swap(false, Ordering::SeqCst);
    if lost {
        pending.clear();
        let _ = inbox.queue.receiver.drain();
    }
    if lost {
        let at = clock
            .as_deref()
            .map_or_else(|| Instant::from(&Clock::default()), Instant::from);
        inputs.write(NativeWheelInput {
            window: None,
            position: Vec2::ZERO,
            delta: Vec2::ZERO,
            phase: WheelPhase::Cancel,
            at,
            has_native_event: false,
            precise: false,
            modifiers: KeyModifiers::default(),
        });
    }
    for input in pending {
        if input.window.is_some_and(|window| !windows.contains(window)) {
            continue;
        }
        inputs.write(input);
    }
}

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug)]
pub struct ExitFullscreenShortcut;

#[cfg(feature = "host")]
#[derive(Message, Clone, Copy, Debug)]
pub struct HideWindowsShortcut;

#[cfg(feature = "host")]
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyboardContextSet;
