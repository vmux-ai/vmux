use bevy_app::{App, Plugin, PreStartup};
use bevy_ecs::prelude::{Commands, On};
use vmux_ecs::UiIpcInput;
use vmux_ecs::event::space::ProjectActivateRequest;
use vmux_ecs::page::{HostedPage, PrewarmPage};

#[cfg(ui)]
use crate::ui::GitPage;

use super::GitHostPlugin;
use super::repository_picker::RepositoryPickerPlugin;

#[vmux_page::page]
pub struct GitPlugin;

impl Plugin for GitPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((GitHostPlugin, RepositoryPickerPlugin));
        #[cfg(ui)]
        app.add_plugins(GitPage::plugin());
        app.add_systems(PreStartup, prewarm)
            .add_observer(forward_project_activate)
            .add_plugins(
                Self::manifest()
                    .plugin()
                    .hosted(HostedPage::subtree(crate::GIT_PAGE_URL, "Git"))
                    .alias(HostedPage::subtree(crate::GitUrl::LEGACY_PAGE_URL, "Git")),
            );
    }
}

fn prewarm(mut commands: Commands) {
    commands.spawn(PrewarmPage::host("git", crate::GIT_PAGE_URL, "Git", 1));
}

fn forward_project_activate(
    trigger: On<UiIpcInput<ProjectActivateRequest>>,
    mut commands: Commands,
) {
    commands.trigger(bevy_cef::prelude::UiInput {
        webview: trigger.event().page,
        payload: trigger.event().payload.clone(),
    });
}
