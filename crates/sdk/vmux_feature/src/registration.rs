#[cfg(target_os = "macos")]
pub use crate::driver::native::{Endpoint, EndpointOps};
use bevy_app::{App, Plugin};

#[vmux_page::page(owner = Feature)]
pub struct FeaturePagePlugin;

impl Plugin for FeaturePagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(crate::manifest::FeaturePlugin::<Feature>::default());
        #[cfg(any(target_os = "ios", target_os = "macos"))]
        app.add_plugins(crate::ui::FeaturesPage::plugin());
        #[cfg(target_os = "macos")]
        app.add_plugins(
            vmux_ecs::page::PageManifestOps(&Self::manifest())
                .plugin()
                .hosted(vmux_ecs::page::HostedPage::subtree(
                    Self::url(),
                    crate::ui::FeaturesPage::page().title,
                )),
        )
        .add_plugins(crate::host::FeatureHostPlugin);
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<crate::FeaturePlugin>(),
            "FeaturePagePlugin requires FeaturePlugin"
        );
    }
}

#[vmux_feature::manifest("feature.ron")]
pub(crate) struct Feature;
