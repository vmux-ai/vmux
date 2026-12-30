use bevy_app::App;
use vmux_manifest::manifest;

pub struct ManifestPlugin;

impl bevy_app::Plugin for ManifestPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(manifest::ManifestPlugin::new(crate::Feature::MANIFEST));
    }
}
