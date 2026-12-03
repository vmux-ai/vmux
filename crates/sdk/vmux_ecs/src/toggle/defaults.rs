use bevy_app::{App, Plugin};

use super::{Disabled, TogglePlugin};
use crate::{Collapsed, Pin};

pub struct TogglesPlugin;

impl Plugin for TogglesPlugin {
    fn build(&self, app: &mut App) {
        app.register_type::<Pin>()
            .register_type::<Collapsed>()
            .register_type::<Disabled>();
        if !app.is_plugin_added::<TogglePlugin<Pin>>() {
            app.add_plugins(TogglePlugin::<Pin>::default());
        }
        if !app.is_plugin_added::<TogglePlugin<Collapsed>>() {
            app.add_plugins(TogglePlugin::<Collapsed>::default());
        }
        if !app.is_plugin_added::<TogglePlugin<Disabled>>() {
            app.add_plugins(TogglePlugin::<Disabled>::default());
        }
    }
}
