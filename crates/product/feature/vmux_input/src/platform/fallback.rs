use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, PopulatedMessageReader};
use vmux_api::input::KeyModifiers;

use super::InputPlatform;
use super::codec::{DEFAULT_DOUBLE_CLICK_MS, InputKeyboardLayout};
use crate::keyboard::{KeyboardEffect, KeyboardRouteSet};

pub(crate) struct Host;

impl InputPlatform for Host {
    fn current_modifiers() -> KeyModifiers {
        KeyModifiers::default()
    }

    fn keyboard_layout() -> InputKeyboardLayout {
        InputKeyboardLayout::default()
    }

    fn double_click_interval_ms() -> u32 {
        DEFAULT_DOUBLE_CLICK_MS
    }

    fn primary_modifier_is_super() -> bool {
        false
    }
}

pub(crate) struct FallbackKeyboardPlugin;

impl Plugin for FallbackKeyboardPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, apply.after(KeyboardRouteSet));
    }
}

fn apply(mut effects: PopulatedMessageReader<KeyboardEffect>) {
    for effect in effects.read() {
        let _ = (effect.stream, effect.token, effect.forward);
    }
}
