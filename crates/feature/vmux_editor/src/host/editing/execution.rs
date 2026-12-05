use bevy::prelude::*;

pub(in crate::host) use crate::driver::clipboard::ClipboardHandle;

use super::{document, effects, input, projection};

pub(in crate::host) struct EditExecutionPlugin;

impl Plugin for EditExecutionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((document::DocumentPlugin, input::InputPlugin))
            .init_non_send::<ClipboardHandle>()
            .add_plugins((projection::ProjectionPlugin, effects::EffectsPlugin));
    }
}
