use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::session::{ProviderArchiveCompleted, ProviderArchiveWriteRequest};

mod refresh;
#[cfg(test)]
mod tests;
mod write;

pub(super) struct ArchivePlugin;

impl Plugin for ArchivePlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ProviderArchiveWriteRequest>()
            .add_message::<ProviderArchiveCompleted>()
            .add_plugins((write::WritePlugin, refresh::RefreshPlugin));
    }
}

#[derive(Component)]
#[component(storage = "SparseSet")]
pub(super) struct RefreshRequested;
