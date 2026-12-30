use bevy_app::{App, Plugin};

mod local;
mod provider;

pub(super) struct IntakePlugin;

impl Plugin for IntakePlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((local::LocalIntakePlugin, provider::ProviderIntakePlugin));
    }
}
