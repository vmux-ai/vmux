use bevy_app::{App, Plugin};

pub struct FeatureFlagsPlugin;

impl Plugin for FeatureFlagsPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(crate::platform::FeatureFlagsPlatformPlugin);
    }
}
