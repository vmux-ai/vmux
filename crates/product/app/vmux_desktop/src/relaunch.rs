use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_api::service::RelaunchRequest;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};
use vmux_profile::ProfileSwitchRequested;
use vmux_window::relaunch::{
    RelaunchExeRequest, RelaunchExeSpawned, RelaunchPlugin as WindowRelaunchPlugin, RelaunchSet,
};

pub struct RelaunchPlugin;

impl Plugin for RelaunchPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            WindowRelaunchPlugin,
            UiIpcEventPlugin::<(RelaunchRequest,)>::default(),
        ))
        .add_message::<ProfileSwitchRequested>()
        .add_message::<RelaunchApplication>()
        .add_message::<LaunchProfile>()
        .add_observer(restart_request)
        .add_systems(
            Update,
            (request_profile_launch, relaunch, launch_profiles)
                .chain()
                .before(RelaunchSet::Spawn),
        )
        .add_systems(Update, complete.after(RelaunchSet::Spawn));
    }
}

#[derive(Message)]
struct RelaunchApplication;

#[derive(Message)]
struct LaunchProfile(String);

fn relaunch(
    mut requests: MessageReader<RelaunchApplication>,
    mut spawns: MessageWriter<RelaunchExeRequest>,
) {
    if requests.read().count() == 0 {
        return;
    }
    let profile = vmux_profile::Profile::current();
    spawns.write(RelaunchExeRequest {
        profile: profile.id().to_string(),
        restarting: true,
    });
}

fn launch_profiles(
    mut requests: MessageReader<LaunchProfile>,
    mut spawns: MessageWriter<RelaunchExeRequest>,
) {
    let Some(LaunchProfile(profile)) = requests.read().last() else {
        return;
    };
    spawns.write(RelaunchExeRequest {
        profile: profile.clone(),
        restarting: false,
    });
}

fn complete(
    mut spawned: MessageReader<RelaunchExeSpawned>,
    mut exits: MessageWriter<AppExit>,
    mut commands: Commands,
) {
    let Some(event) = spawned.read().last() else {
        return;
    };
    if event.restarting {
        bevy_log::info!("relaunching");
        commands.insert_resource(vmux_transport::Restarting);
    } else {
        bevy_log::info!(profile = %event.profile, "switching profile");
    }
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
