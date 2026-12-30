use bevy_app::prelude::{App, Plugin, Update};
use bevy_ecs::prelude::{IntoScheduleConfigs, PopulatedMessageReader};
use vmux_api::input::KeyModifiers;

use super::codec::{DEFAULT_DOUBLE_CLICK_MS, InputKeyboardLayout};
use crate::InputEnvironment;
use crate::keyboard::{KeyboardEffect, KeyboardRouteSet};

impl From<()> for InputEnvironment {
    fn from((): ()) -> Self {
        Self {
            layout: InputKeyboardLayout::default(),
            double_click_interval_ms: DEFAULT_DOUBLE_CLICK_MS,
            primary_modifier_is_super: false,
            modifiers: KeyModifiers::default(),
        }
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
