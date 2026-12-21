#[cfg(not(target_os = "ios"))]
use vmux_api::input::KeyModifiers;

#[cfg(not(target_os = "ios"))]
#[derive(bevy::prelude::Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKey {
    pub key: bevy::input::keyboard::KeyCode,
    pub modifiers: KeyModifiers,
}

#[cfg(not(target_os = "ios"))]
impl From<NativeKey> for vmux_command::KeyCombo {
    fn from(value: NativeKey) -> Self {
        Self::from(&value)
    }
}

#[cfg(not(target_os = "ios"))]
impl From<&NativeKey> for vmux_command::KeyCombo {
    fn from(value: &NativeKey) -> Self {
        Self {
            key: value.key,
            modifiers: vmux_command::Modifiers {
                ctrl: value.modifiers.ctrl,
                alt: value.modifiers.alt,
                shift: value.modifiers.shift,
                super_key: value.modifiers.super_key,
            },
        }
    }
}

#[cfg(not(target_os = "ios"))]
#[derive(bevy::prelude::Component)]
pub struct ConsumesNativeKey;

#[cfg(not(target_os = "ios"))]
#[derive(bevy::prelude::Component)]
pub struct PassesNativeKey;

#[cfg(not(target_os = "ios"))]
#[derive(bevy::prelude::Component)]
pub struct NativeKeyCapture;

#[cfg(not(target_os = "ios"))]
#[derive(bevy::prelude::Message, Clone, Debug)]
pub struct NativeKeyInput {
    pub key: Option<bevy::input::keyboard::KeyCode>,
    pub native_code: u16,
    pub text: String,
    pub modifiers: KeyModifiers,
    pub repeat: bool,
    pub captured: bool,
    pub claim: Option<bevy::prelude::Entity>,
    pub pressed_at_ms: i64,
}

#[cfg(not(target_os = "ios"))]
pub struct NativeKeyRelease<'a>(pub &'a NativeKeyInput);

#[cfg(not(target_os = "ios"))]
impl NativeKeyRelease<'_> {
    pub fn releases_capture(&self) -> bool {
        self.0.key == Some(bevy::input::keyboard::KeyCode::Tab)
            && !self.0.modifiers.ctrl
            && !self.0.modifiers.alt
            && !self.0.modifiers.super_key
    }
}

#[cfg(not(target_os = "ios"))]
#[derive(bevy::prelude::SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKeyClaimSet;

#[cfg(not(target_os = "ios"))]
#[derive(bevy::prelude::SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKeyInputSet;
