use bevy_app::{App, Plugin};

pub struct SessionHostPlugin;

impl Plugin for SessionHostPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            crate::SessionDomainPlugin,
            crate::provider::ProviderPlugin,
            crate::QueuePlugin,
            crate::history::HistoryPlugin,
            crate::PlanPlugin,
        ));
    }
}
