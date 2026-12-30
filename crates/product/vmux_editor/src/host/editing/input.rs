use bevy_app::prelude::*;

#[cfg(test)]
pub(super) use syntax::{CommandBatch, ParsedFixtureRequest};
pub(super) use syntax::{ExInputRequest, KeyInputRequest};

mod dispatch;
mod syntax;

pub(crate) struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(dispatch::DispatchPlugin);
    }
}
