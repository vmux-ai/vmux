use bevy_app::{App, Plugin};
use vmux_feature::manifest::FeaturePlugin;
use vmux_git::GitHostPlugin;
use vmux_tui_dom::TuiPageRegistration;

use catalog::GitTuiCatalogPlugin;
pub use root::Page;

mod catalog;
mod dashboard;
mod diff;
mod modals;
mod panels;
mod root;
mod state;

struct GitTuiManifest;

pub struct GitTuiPlugin;

impl Plugin for GitTuiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::<GitTuiManifest>::from_source(include_str!(
                "../../feature/vmux_git_ui/src/vmux.ron"
            )),
            GitHostPlugin,
            GitTuiCatalogPlugin,
        ));
        app.world_mut()
            .spawn((TuiPageRegistration::subtree(vmux_git::GIT_PAGE_URL, Page),));
        app.world_mut().spawn((TuiPageRegistration::subtree(
            vmux_git::GitUrl::LEGACY_PAGE_URL,
            Page,
        ),));
    }
}
