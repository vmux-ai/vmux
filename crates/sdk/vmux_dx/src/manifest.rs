use bevy_app::App;
use vmux_feature::manifest::FeaturePlugin;

pub struct ManifestPlugin;

impl bevy_app::Plugin for ManifestPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(FeaturePlugin::new(crate::Feature::MANIFEST));
    }
}
