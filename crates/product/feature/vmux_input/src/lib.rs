#[cfg(feature = "host")]
use bevy::prelude::*;
#[cfg(feature = "host")]
use bevy::prelude::{App, Plugin};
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
pub use platform_codec::{InputDisplayBackend, InputKeyboardLayout};
#[cfg(feature = "host")]
pub use pointer::{
    PointerCapture, PointerCaptureMut, PointerCaptureRef, PointerInbox, PointerInboxPort,
    PointerInput, PointerPlugin, PointerSet, PointerState, PointerStateMut, PointerUpdated,
    WindowGesture,
};
#[cfg(feature = "host")]
pub use settings::RecordingSettings;
#[cfg(feature = "host")]
pub use wheel::{
    NativeWheelInput, WheelInbox, WheelInboxHandle, WheelInputSet, WheelPhase, WheelPlugin,
};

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
#[allow(dead_code)]
mod platform_codec;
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
#[derive(Component, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyboardContext {
    pub page_owns_escape: bool,
    pub text_entry_owns_keys: bool,
}

#[cfg(feature = "host")]
#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyboardContextSet;
