use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::{document, effects, input, projection};

#[derive(Component)]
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
            .add_plugins((projection::ProjectionPlugin, effects::EffectsPlugin));
        let world = app.world_mut();
        if world
            .query::<&ClipboardHandle>()
            .iter(world)
            .next()
            .is_none()
        {
            world.spawn((Name::new("Editor clipboard"), ClipboardHandle::default()));
        }
    }
}
