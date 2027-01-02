use std::path::PathBuf;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_profile::ActiveProfileQuery;

pub(super) use vmux_contract::session::preferences::{
    AgentPreferences, Kind, ProfileRequested, RememberMode, RememberModel, RememberModels,
    RememberModes,
};

pub(super) struct ModelSelectionPlugin;

impl Plugin for ModelSelectionPlugin {
    fn build(&self, app: &mut App) {
        app.add_message::<ProfileRequested>()
            .add_systems(Startup, counter)
            .add_systems(PreUpdate, profile);
    }
}

#[derive(Component, Default)]
pub(super) struct ConfigRequestCounter(pub(super) u64);

fn counter(existing: Query<(), With<ConfigRequestCounter>>, mut commands: Commands) {
    if existing.is_empty() {
        commands.spawn((
            Name::new("ACP configuration requests"),
            ConfigRequestCounter::default(),
        ));
    }
}

fn profile(
    profiles: Query<ActiveProfileQuery>,
    preferences: AgentPreferences,
    mut requests: MessageWriter<ProfileRequested>,
) {
    let Ok(current) = profiles.single() else {
        return;
    };
    let paths = &current.directories.0;
    let profile_dir = PathBuf::from(vmux_profile::StateDirectory(paths));
    if preferences.profile_matches(&profile_dir) {
        return;
    }
    let directory = PathBuf::from(vmux_path::PathIdentity::from(profile_dir));
    if !preferences.profile_matches(&directory) {
        requests.write(ProfileRequested(directory));
    }
}
