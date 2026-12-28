use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use crate::display_map::{DisplayMapBuffer, DisplayMapPlugin, DisplayMapSet};
use crate::rope::{
    HistoryConfig, MultiCursorPlugin, MultiCursorSet, RopeBuffer, UndoHistoryPlugin, UndoHistorySet,
};

pub struct EditorBufferPlugin;

impl Plugin for EditorBufferPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((MultiCursorPlugin, UndoHistoryPlugin, DisplayMapPlugin))
            .configure_sets(
                Update,
                EditorBufferSyncSet
                    .after(MultiCursorSet::Edit)
                    .after(UndoHistorySet::Redo)
                    .before(DisplayMapSet::Reconcile),
            )
            .add_systems(Update, sync_display.in_set(EditorBufferSyncSet));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EditorBufferSyncSet;

#[derive(Component, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[require(RopeBuffer, HistoryConfig, DisplayMapBuffer)]
pub struct EditorBuffer;

fn sync_display(mut buffers: Query<(&RopeBuffer, &mut DisplayMapBuffer), Changed<RopeBuffer>>) {
    for (rope_buffer, mut display_buffer) in &mut buffers {
        display_buffer.rope = rope_buffer.rope.clone();
        display_buffer.revision = display_buffer.revision.wrapping_add(1);
    }
}
