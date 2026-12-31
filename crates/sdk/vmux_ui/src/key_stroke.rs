use dioxus::prelude::KeyboardData;
use dioxus::prelude::ModifiersInteraction;
use dioxus::prelude::keyboard_types::Modifiers;
use vmux_api::input::{KeyModifiers, KeyStroke};

pub struct PressedKey<'a>(pub &'a KeyboardData);

impl From<PressedKey<'_>> for Option<KeyStroke> {
    fn from(pressed: PressedKey<'_>) -> Self {
        if pressed.0.is_composing() {
            return None;
        }

        let key = pressed.0.key().to_string();
        let text = (key.chars().count() == 1).then(|| key.clone());
        let modifiers = pressed.0.modifiers();

        Some(KeyStroke {
            key,
            code: pressed.0.code().to_string(),
            mods: KeyModifiers {
                ctrl: modifiers.contains(Modifiers::CONTROL),
                shift: modifiers.contains(Modifiers::SHIFT),
                alt: modifiers.contains(Modifiers::ALT),
                super_key: modifiers.contains(Modifiers::META),
            },
            text,
            repeat: pressed.0.is_auto_repeating(),
        })
    }
}
