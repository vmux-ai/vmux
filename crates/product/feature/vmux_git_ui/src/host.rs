use bevy_app::{App, Plugin, PreStartup};
use bevy_ecs::prelude::Commands;
use vmux_ecs::page::{HostedPage, PrewarmPage};
use vmux_feature::manifest::FeaturePlugin;
use vmux_git::GitHostPlugin;

use catalog::CatalogPlugin;
use commands::CommandsPlugin;
use repository_picker::RepositoryPickerPlugin;

mod catalog;
mod commands;
mod repository_picker;

#[vmux_page::page]
pub struct GitUiPlugin;

impl Plugin for GitUiPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::new(crate::Feature::MANIFEST),
            GitHostPlugin,
            CatalogPlugin,
            CommandsPlugin,
            RepositoryPickerPlugin,
        ))
        .add_systems(PreStartup, prewarm)
        .add_plugins(
            vmux_ecs::page::PageManifestPlugin::new(Self::manifest())
                .hosted(HostedPage::subtree(vmux_git::GIT_PAGE_URL, "Git"))
                .alias(HostedPage::subtree(
                    vmux_git::GitUrl::LEGACY_PAGE_URL,
                    "Git",
                )),
        );
        #[cfg(feature = "ui")]
        app.add_plugins(crate::ui::GitPage::plugin());
    }
}

fn prewarm(mut commands: Commands) {
    commands.spawn(PrewarmPage::host("git", vmux_git::GIT_PAGE_URL, "Git", 1));
}
