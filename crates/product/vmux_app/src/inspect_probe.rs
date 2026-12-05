use bevy_app::{App, Plugin};
use vmux_inspect::{DeclaredPlugin, InspectProbePlugin, PluginGraphCatalog};

use crate::VmuxPlugin;

pub struct VmuxInspectPlugin;

impl Plugin for VmuxInspectPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<InspectProbePlugin>() {
            app.add_plugins(InspectProbePlugin);
        }
        let entries = VmuxPlugin::PLUGIN_GRAPH
            .iter()
            .map(|entry| DeclaredPlugin {
                option: entry.option,
                feature: entry.feature,
                compiled: entry.compiled,
                enabled: entry.compiled,
                plugins: entry.plugins,
                presets: entry.presets,
                requires: entry.requires,
                source_file: entry.source_file,
                source_line: entry.source_line,
            })
            .collect();
        app.world_mut()
            .resource_mut::<PluginGraphCatalog>()
            .set(entries);
    }
}
