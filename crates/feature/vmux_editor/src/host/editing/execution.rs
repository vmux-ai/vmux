use bevy::prelude::*;

use super::{document, effects, input, projection};

pub(in crate::host) struct EditExecutionPlugin;

impl Plugin for EditExecutionPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((document::DocumentPlugin, input::InputPlugin))
            .init_non_send::<ClipboardHandle>()
            .add_plugins((projection::ProjectionPlugin, effects::EffectsPlugin));
    }
}

pub(in crate::host) struct ClipboardHandle(pub(in crate::host) Option<arboard::Clipboard>);

impl Default for ClipboardHandle {
    fn default() -> Self {
        Self(arboard::Clipboard::new().ok())
    }
}
