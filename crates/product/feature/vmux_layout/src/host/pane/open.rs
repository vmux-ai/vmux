use bevy::prelude::*;
use vmux_api::open_target::PaneDirection;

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

#[derive(Message, Clone)]
pub struct OpenBesideRequest {
    pub pane: Entity,
    pub direction: Option<PaneDirection>,
    pub url: String,
    pub request_id: Option<[u8; 16]>,
    pub focus: bool,
}
