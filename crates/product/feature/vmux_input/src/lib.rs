use bevy::prelude::*;
use bevy::prelude::{App, Plugin};

pub use capture::*;
pub use native_key::{
    ConsumesNativeKey, NativeKey, NativeKeyCapture, NativeKeyClaimSet, NativeKeyInput,
    NativeKeyInputSet, NativeKeyRelease, PassesNativeKey,
};
pub use pointer::{
    PointerCapture, PointerCaptureMut, PointerCaptureRef, PointerInbox, PointerInboxHandle,
    PointerInput, PointerPlugin, PointerSet, PointerState, PointerStateMut, PointerUpdated,
    WindowGesture,
};
pub use settings::RecordingSettings;
pub use wheel::{
    NativeWheelInput, WheelInbox, WheelInboxHandle, WheelInputSet, WheelPhase, WheelPlugin,
};

#[vmux_feature::manifest]
pub struct Feature;

mod capture;
#[cfg(target_os = "macos")]
mod driver;
#[cfg(all(host, any(target_os = "macos", test)))]
mod keyboard;
mod native_key;
mod pointer;
mod settings;
mod wheel;

pub struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<WheelPlugin>() {
            app.add_plugins(WheelPlugin);
        }
        app.add_plugins((
            PointerPlugin,
            capture::CapturePlugin,
            vmux_feature::settings::SettingsSectionPlugin::<RecordingSettings>::default(),
            vmux_ecs::UiIpcEventPlugin::<(
                vmux_api::input::KeyStroke,
                vmux_api::input::KeyContextRequest,
            )>::default(),
        ));
        #[cfg(all(host, any(target_os = "macos", test)))]
        app.add_plugins(keyboard::KeyboardPlugin);
    }
}

#[derive(Message, Clone, Copy, Debug)]
pub struct ExitFullscreenShortcut;

#[derive(Message, Clone, Copy, Debug)]
pub struct HideWindowsShortcut;

#[derive(Component, Default, Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyboardContext {
    pub page_owns_escape: bool,
    pub text_entry_owns_keys: bool,
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct KeyboardContextSet;
