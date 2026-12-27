#[cfg(feature = "host")]
use bevy_app::prelude::*;
#[cfg(feature = "host")]
use bevy_app::prelude::{App, Plugin};
use bevy_ecs::prelude::*;
#[cfg(feature = "host")]
use platform::{Host, InputPlatform};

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
pub use wheel::{NativeWheelInput, WheelInbox, WheelInputSet, WheelPhase, WheelPlugin, WheelQueue};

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
            .add_plugins((
                WheelPlugin,
                PointerPlugin,
                capture::CapturePlugin,
                keyboard::KeyboardPlugin,
                vmux_feature::settings::SettingsSectionPlugin::<RecordingSettings>::default(),
                vmux_ecs::UiIpcEventPlugin::<(
                    vmux_api::input::KeyStroke,
                    vmux_api::input::KeyContextRequest,
                )>::default(),
            ))
            .add_systems(Startup, sync_environment);
    }
}

#[cfg(feature = "host")]
#[derive(Resource, Clone, Debug, Default, PartialEq, Eq)]
pub struct InputEnvironment {
    pub layout: InputKeyboardLayout,
    pub double_click_interval_ms: u32,
    pub primary_modifier_is_super: bool,
    pub modifiers: vmux_api::input::KeyModifiers,
}

#[cfg(feature = "host")]
fn sync_environment(mut env: ResMut<InputEnvironment>) {
    env.layout = Host::keyboard_layout();
    env.double_click_interval_ms = Host::double_click_interval_ms();
    env.primary_modifier_is_super = Host::primary_modifier_is_super();
    env.modifiers = Host::current_modifiers();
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
