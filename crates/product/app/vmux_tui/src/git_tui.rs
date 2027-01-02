use bevy_app::{App, Plugin};
use vmux_contract::git_ui::GitUiBridgePlugin;
use vmux_contract::git_url::{GIT_PAGE_URL, GitFeature, LEGACY_GIT_PAGE_URL, PROJECTS_PAGE_URL};
use vmux_git::{GitReviewPlugin, RouteCodec};
use vmux_manifest::manifest::ManifestPlugin;
use vmux_ui::tui::{TuiPageRegistration, TuiPageRegistrationMount};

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
            ManifestPlugin::new(GitFeature::MANIFEST),
            GitReviewPlugin {
                routes: RouteCodec {
                    scheme: "git",
                    legacy_prefix: Some(LEGACY_GIT_PAGE_URL),
                    attached_prefixes: &[PROJECTS_PAGE_URL],
                },
            },
            GitUiBridgePlugin,
        ));
        app.world_mut().spawn((
            TuiPageRegistration {
                url: GIT_PAGE_URL,
                owns_subtree: true,
            },
            TuiPageRegistrationMount(Page as fn() -> _),
        ));
        app.world_mut().spawn((
            TuiPageRegistration {
                url: LEGACY_GIT_PAGE_URL,
                owns_subtree: true,
            },
            TuiPageRegistrationMount(Page as fn() -> _),
        ));
    }
}
