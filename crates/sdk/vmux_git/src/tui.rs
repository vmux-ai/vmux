use bevy_app::{App, Plugin};
use vmux_tui_dom::TuiPageRegistration;

use crate::GitHostPlugin;
pub use root::Page;

mod dashboard;
mod diff;
mod modals;
mod panels;
mod root;

pub struct GitTuiPlugin;

impl Plugin for GitTuiPlugin {
    fn build(&self, app: &mut App) {
        if !app.is_plugin_added::<GitHostPlugin>() {
            app.add_plugins(GitHostPlugin);
        }
        app.world_mut()
            .spawn((TuiPageRegistration::subtree(crate::GIT_PAGE_URL, Page),));
        app.world_mut().spawn((TuiPageRegistration::subtree(
            crate::GitUrl::LEGACY_PAGE_URL,
            Page,
        ),));
    }
}
