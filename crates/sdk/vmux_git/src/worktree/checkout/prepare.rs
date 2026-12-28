use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

use super::PrepareSet;

mod head;
mod locate;

pub(super) struct PreparePlugin;

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum PreparePhase {
    Locate,
    Acquire,
    Head,
}

impl Plugin for PreparePlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            (
                PreparePhase::Locate,
                PreparePhase::Acquire,
                PreparePhase::Head,
            )
                .chain()
                .in_set(PrepareSet),
        )
        .add_plugins((locate::PrepareLocatePlugin, head::PrepareHeadPlugin));
    }
}
