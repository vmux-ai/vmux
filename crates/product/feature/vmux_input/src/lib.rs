#[cfg(feature = "host")]
use std::mem;
#[cfg(feature = "host")]
use std::sync::atomic::Ordering;

#[cfg(feature = "host")]
use bevy_app::prelude::*;
#[cfg(feature = "host")]
use bevy_app::prelude::{App, Plugin};
#[cfg(feature = "host")]
use bevy_ecs::prelude::*;
#[cfg(feature = "host")]
use bevy_math::Vec2;
#[cfg(feature = "host")]
use bevy_window::Window;
#[cfg(feature = "host")]
use vmux_api::input::KeyModifiers;
#[cfg(feature = "host")]
use vmux_ecs::time::Clock;

#[cfg(feature = "host")]
pub use capture::*;
#[cfg(feature = "host")]
pub use native_key::{
    ConsumesNativeKey, NativeKey, NativeKeyCapture, NativeKeyClaimSet, NativeKeyInput,
    NativeKeyInputSet, PassesNativeKey,
};
#[cfg(feature = "host")]
pub use platform::{InputDisplayBackend, InputKeyboardLayout};
#[cfg(feature = "host")]
pub use pointer::{
    PointerButtons, PointerCapture, PointerClaim, PointerInbox, PointerInput, PointerMailbox,
    PointerPlugin, PointerSet, PointerState, PointerTransition, PointerUpdated, WindowGesture,
};
#[cfg(feature = "host")]
pub use settings::RecordingSettings;
#[cfg(feature = "host")]
pub use vmux_ecs::input::KeyboardContext;
#[cfg(feature = "host")]
pub use wheel::{NativeWheelInput, WheelInbox, WheelInputSet, WheelPhase, WheelQueue};

#[cfg(feature = "host")]
#[vmux_feature::manifest]
pub struct Feature;

#[cfg(feature = "host")]
mod capture;
#[cfg(feature = "host")]
mod keyboard;
#[cfg(feature = "host")]
mod native_key;
#[cfg(feature = "host")]
mod platform;
#[cfg(feature = "host")]
mod pointer;
#[cfg(feature = "host")]
mod settings;
#[cfg(feature = "host")]
mod wheel;

#[cfg(feature = "host")]
pub struct InputPlugin;

#[cfg(feature = "host")]
impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.init_resource::<InputEnvironment>()
            .add_message::<NativeWheelInput>()
            .add_plugins((
                PointerPlugin,
                capture::CapturePlugin,
                keyboard::KeyboardPlugin,
                vmux_feature::settings::SettingsSectionPlugin::<RecordingSettings>::default(),
                vmux_ecs::UiIpcEventPlugin::<(
                    vmux_api::input::KeyStroke,
                    vmux_api::input::KeyContextRequest,
                )>::default(),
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
pub struct InputEnvironment {
    pub layout: InputKeyboardLayout,
    pub double_click_interval_ms: u32,
    pub primary_modifier_is_super: bool,
    pub modifiers: KeyModifiers,
}

#[cfg(feature = "host")]
fn sync_environment(mut env: ResMut<InputEnvironment>) {
    *env = InputEnvironment::from(());
}

#[cfg(feature = "host")]
fn receive_wheel(
    If(inbox): If<Single<&WheelInbox>>,
    windows: Query<(), With<Window>>,
    clock: Option<Res<Clock>>,
    mut inputs: MessageWriter<NativeWheelInput>,
) {
    let (lost, pending) = {
        let mut pending = inbox
            .queue
            .pending
            .lock()
            .unwrap_or_else(|error| error.into_inner());
        let lost = inbox.queue.lost.swap(false, Ordering::SeqCst);
        if lost {
            pending.clear();
        }
        (lost, mem::take(&mut *pending))
    };
    if lost {
        let at = clock
            .as_deref()
            .map_or_else(|| Clock::real().now(), |clock| clock.now());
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
