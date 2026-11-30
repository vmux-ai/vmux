use bevy::prelude::*;

pub(in crate::host::pane) struct BesideOpenPlugin;

impl Plugin for BesideOpenPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<crate::placement::PlacementPlugin>() {
            app.add_plugins(crate::placement::PlacementPlugin);
        }
    }
}
