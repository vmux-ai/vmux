use bevy_app::prelude::*;

pub(in crate::host::pane) struct BesideOpenPlugin;

impl Plugin for BesideOpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(crate::placement::PlacementPlugin);
    }
}
