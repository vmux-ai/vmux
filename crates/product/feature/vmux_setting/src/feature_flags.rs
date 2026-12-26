use bevy_app::{App, Plugin};
#[cfg(not(target_os = "ios"))]
use vmux_ecs::page::{HostedPage, PageManifestPlugin};
use vmux_feature::manifest::FeaturePlugin;
#[cfg(not(target_os = "ios"))]
pub use vmux_flag::http::AdminEndpoint as Endpoint;

#[cfg(not(target_os = "ios"))]
mod access;
pub mod administration;
#[cfg(not(target_os = "ios"))]
mod host;
pub mod state;
mod ui;

#[vmux_page::page(owner = crate::Feature, page = "features")]
pub struct FeaturePagePlugin;

impl Plugin for FeaturePagePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            ui::FeaturesPage::plugin(),
        ));
        #[cfg(not(target_os = "ios"))]
        app.add_plugins(
            PageManifestPlugin::new(Self::manifest()).hosted(HostedPage::subtree(
                Self::url(),
                ui::FeaturesPage::page().title,
            )),
        )
        .add_plugins(host::FeatureHostPlugin);
    }

    fn finish(&self, app: &mut App) {
        assert!(
            app.is_plugin_added::<vmux_flag::RuntimePlugin>(),
            "FeaturePagePlugin requires vmux_flag::RuntimePlugin"
        );
    }
}
