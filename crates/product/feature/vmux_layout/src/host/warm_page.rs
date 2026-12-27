use bevy_app::prelude::*;
use bevy_ecs::prelude::*;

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
        app.add_plugins((PoolPlugin, OpenPlugin));
    }
}

#[derive(SystemSet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PrewarmPageOpenSet;
