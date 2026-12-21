use bevy_app::{App, Plugin, PreStartup};
use bevy_ecs::prelude::Commands;
use vmux_ecs::page::{HostedPage, PrewarmPage};

#[cfg(target_os = "macos")]
use crate::ui::GitPage;

use super::GitHostPlugin;
use super::repository_picker::RepositoryPickerPlugin;

#[vmux_page::page]
pub struct GitPlugin;

impl Plugin for GitPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((GitHostPlugin, RepositoryPickerPlugin));
        #[cfg(target_os = "macos")]
        app.add_plugins(GitPage::plugin());
        app.add_systems(PreStartup, prewarm).add_plugins(
            vmux_ecs::page::PageManifestOps(&Self::manifest())
                .plugin()
                .hosted(HostedPage::subtree(crate::GIT_PAGE_URL, "Git"))
                .alias(HostedPage::subtree(crate::GitUrl::LEGACY_PAGE_URL, "Git")),
        );
    }
}

fn prewarm(mut commands: Commands) {
    commands.spawn(PrewarmPage::host("git", crate::GIT_PAGE_URL, "Git", 1));
}
