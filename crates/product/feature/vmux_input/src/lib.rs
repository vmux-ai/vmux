#[cfg(feature = "host")]
use bevy::prelude::*;
#[cfg(feature = "host")]
use bevy::prelude::{App, Plugin};

#[cfg(feature = "host")]
pub use capture::*;
#[cfg(feature = "host")]
pub use native_key::{
    ConsumesNativeKey, NativeKey, NativeKeyCapture, NativeKeyClaimSet, NativeKeyInput,
    NativeKeyInputSet, PassesNativeKey,
};
#[cfg(feature = "host")]
pub use pointer::{
    PointerCapture, PointerCaptureMut, PointerCaptureRef, PointerInbox, PointerInboxHandle,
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
#[cfg(all(feature = "host", any(target_os = "macos", test)))]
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
        app.add_plugins((
            WheelPlugin,
            PointerPlugin,
            capture::CapturePlugin,
            vmux_feature::settings::SettingsSectionPlugin::<RecordingSettings>::default(),
            vmux_ecs::UiIpcEventPlugin::<(
                vmux_api::input::KeyStroke,
                vmux_api::input::KeyContextRequest,
            )>::default(),
        ));
        #[cfg(any(target_os = "macos", test))]
        app.add_plugins(keyboard::KeyboardPlugin);
    }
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
