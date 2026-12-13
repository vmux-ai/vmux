use bevy_app::prelude::*;

pub(super) use syntax::{ExInputRequest, KeyInputRequest};
#[cfg(test)]
pub(super) use syntax::{ParsedFixtureRequest, SyntaxInput};

mod dispatch;
mod syntax;

pub(crate) struct InputPlugin;

impl Plugin for InputPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(dispatch::DispatchPlugin);
    }
}
