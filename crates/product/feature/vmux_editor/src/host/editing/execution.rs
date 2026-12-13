use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{document, effects, input, projection};

#[derive(Resource)]
pub(in crate::host) struct ClipboardHandle(pub(crate) bool);

impl Default for ClipboardHandle {
    fn default() -> Self {
        Self(true)
    }
}

pub(in crate::host) struct EditExecutionPlugin;

impl Plugin for EditExecutionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((document::DocumentPlugin, input::InputPlugin))
            .init_resource::<ClipboardHandle>()
            .add_plugins((projection::ProjectionPlugin, effects::EffectsPlugin));
    }
}
