use bevy_app::{App, Plugin};
use vmux_contract::git_url::{GIT_PAGE_URL, GitFeature, LEGACY_GIT_PAGE_URL, PROJECTS_PAGE_URL};
use vmux_feature::manifest::FeaturePlugin;
use vmux_git::{GitReviewPlugin, RouteCodec};
use vmux_ui::tui::TuiPageRegistration;

pub use root::Page;

mod dashboard;
mod diff;
mod modals;
mod panels;
mod root;

pub struct GitTuiPlugin;

impl Plugin for GitTuiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(GitFeature::MANIFEST),
            GitReviewPlugin {
                routes: RouteCodec {
                    scheme: "git",
                    legacy_prefix: Some(LEGACY_GIT_PAGE_URL),
                    attached_prefixes: &[PROJECTS_PAGE_URL],
                },
            },
        ));
        app.world_mut()
            .spawn((TuiPageRegistration::subtree(GIT_PAGE_URL, Page),));
        app.world_mut()
            .spawn((TuiPageRegistration::subtree(LEGACY_GIT_PAGE_URL, Page),));
    }
}
