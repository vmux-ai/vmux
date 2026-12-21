use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::profile::CurrentProfile;

pub(super) use vmux_session::preferences::{
    AgentPreferences, Kind, ModelSelectionSet, ProfileRequested, RememberMode, RememberModel,
    RememberModels, RememberModes,
};

pub(super) struct ModelSelectionPlugin;

impl bevy_app::prelude::Plugin for ModelSelectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ProfileRequested>()
            .add_systems(Startup, counter)
            .add_systems(PreUpdate, profile);
    }
}

#[derive(Component, Default)]
pub(super) struct AcpSessionConfigRequestCounter(pub(super) u64);

fn counter(existing: Query<(), With<AcpSessionConfigRequestCounter>>, mut commands: Commands) {
    if existing.is_empty() {
        commands.spawn((
            Name::new("ACP configuration requests"),
            AcpSessionConfigRequestCounter::default(),
        ));
    }
}

fn profile(
    current: CurrentProfile,
    preferences: AgentPreferences,
    mut requests: MessageWriter<ProfileRequested>,
) {
    let Some(paths) = current.paths() else {
        return;
    };
    if preferences.profile_matches(&paths.profile()) {
        return;
    }
    let directory = std::path::PathBuf::from(vmux_path::PathIdentity::resolve(paths.profile()));
    if !preferences.profile_matches(&directory) {
        requests.write(ProfileRequested(directory));
    }
}
