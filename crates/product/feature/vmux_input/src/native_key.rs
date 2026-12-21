use vmux_api::input::KeyModifiers;

#[derive(bevy::prelude::Component, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKey {
    pub key: bevy::input::keyboard::KeyCode,
    pub modifiers: KeyModifiers,
}

impl From<NativeKey> for vmux_command::KeyCombo {
    fn from(value: NativeKey) -> Self {
        Self::from(&value)
    }
}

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

#[derive(bevy::prelude::Component)]
pub struct ConsumesNativeKey;

#[derive(bevy::prelude::Component)]
pub struct PassesNativeKey;

#[derive(bevy::prelude::Component)]
pub struct NativeKeyCapture;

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

#[derive(bevy::prelude::SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKeyClaimSet;

#[derive(bevy::prelude::SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NativeKeyInputSet;
