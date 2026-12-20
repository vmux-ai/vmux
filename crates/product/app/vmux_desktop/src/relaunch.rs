use bevy::prelude::*;
use vmux_api::service::RelaunchRequest;
use vmux_ecs::profile::ProfileSwitchRequested;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};
use vmux_window::relaunch::RelaunchProcess;

pub struct RelaunchPlugin;

impl Plugin for RelaunchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins(UiIpcEventPlugin::<(RelaunchRequest,)>::default())
            .add_message::<ProfileSwitchRequested>()
            .add_message::<RelaunchApplication>()
            .add_message::<LaunchProfile>()
            .add_observer(restart_request)
            .add_systems(
                Update,
                (request_profile_launch, relaunch, launch_profiles).chain(),
            );
    }
}

#[derive(Message)]
struct RelaunchApplication;

#[derive(Message)]
struct LaunchProfile(String);

fn relaunch(
    mut requests: MessageReader<RelaunchApplication>,
    mut exit: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    if requests.read().count() == 0 {
        return;
    }
    let profile = vmux_profile::Profile::current();
    if let Err(error) = RelaunchProcess::spawn_current_exe(profile.id()) {
        bevy::log::error!("failed to spawn relauncher: {error}");
        return;
    }
    bevy::log::info!("relaunching");
    commands.insert_resource(vmux_ecs::service::Restarting);
    exit.write(AppExit::Success);
}

fn launch_profiles(mut requests: MessageReader<LaunchProfile>, mut exits: MessageWriter<AppExit>) {
    let Some(LaunchProfile(profile)) = requests.read().last() else {
        return;
    };
    if let Err(error) = RelaunchProcess::spawn_current_exe(profile) {
        bevy::log::error!("failed to launch profile: {error}");
        return;
    }
    bevy::log::info!(profile, "switching profile");
    exits.write(AppExit::Success);
}

fn restart_request(
    _trigger: On<UiEvent<RelaunchRequest>>,
    mut requests: MessageWriter<RelaunchApplication>,
) {
    requests.write(RelaunchApplication);
}

fn request_profile_launch(
    mut requests: MessageReader<ProfileSwitchRequested>,
    mut launches: MessageWriter<LaunchProfile>,
) {
    let Some(request) = requests.read().last() else {
        return;
    };
    launches.write(LaunchProfile(request.profile_id.clone()));
}
