use bevy_app::prelude::*;
pub use vmux_contract::layout::pane::OpenBesideRequest;

pub(super) use beside::BesideOpenPlugin;
pub(super) use directional::DirectionalOpenPlugin;

mod beside;
mod directional;

pub(super) struct OpenPlugin;

impl Plugin for OpenPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((BesideOpenPlugin, DirectionalOpenPlugin));
    }
}
