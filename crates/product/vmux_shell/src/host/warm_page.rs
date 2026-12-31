use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::LayoutSet;

use open::OpenPlugin;
use pool::PoolPlugin;
pub use pool::{RendererPool, WarmPageSpare};

mod open;
mod pool;
#[cfg(test)]
mod tests;

pub struct PrewarmPagesPlugin;

impl Plugin for PrewarmPagesPlugin {
    fn build(&self, app: &mut App) {
        app.configure_sets(
            Update,
            PrewarmPageOpenSet.in_set(LayoutSet::PrewarmPageOpen),
        )
        .add_plugins((PoolPlugin, OpenPlugin));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PrewarmPageOpenSet;
