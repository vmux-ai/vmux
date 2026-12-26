#[cfg(not(target_os = "ios"))]
pub use crate::host::client::Endpoint;
use bevy_app::{App, Plugin};

#[vmux_page::page(owner = Feature)]
pub struct FeaturePagePlugin;

impl Plugin for FeaturePagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            crate::manifest::FeaturePlugin::new(Feature::MANIFEST),
            crate::ui::FeaturesPage::plugin(),
        ));
        #[cfg(not(target_os = "ios"))]
        app.add_plugins(
            vmux_ecs::page::PageManifestPlugin::new(Self::manifest()).hosted(
                vmux_ecs::page::HostedPage::subtree(
                    Self::url(),
                    crate::ui::FeaturesPage::page().title,
                ),
            ),
        )
        .add_plugins(crate::host::FeatureHostPlugin);
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<vmux_flag::RuntimePlugin>(),
            "FeaturePagePlugin requires vmux_flag::RuntimePlugin"
        );
    }
}

#[vmux_feature::manifest("vmux.ron")]
pub(crate) struct Feature;
