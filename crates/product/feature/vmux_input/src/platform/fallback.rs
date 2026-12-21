use bevy::prelude::{App, Plugin};

pub(crate) struct FallbackKeyboardPlugin;

impl Plugin for FallbackKeyboardPlugin {
    fn build(&self, _app: &mut App) {}
}
