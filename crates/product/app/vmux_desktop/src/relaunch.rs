use std::env;

use bevy_app::prelude::*;
use bevy_ecs::error::{ContextExt, Result as EcsResult, ResultSeverityExt};
use bevy_ecs::prelude::*;
use vmux_api::service::RelaunchRequest;
use vmux_ecs::{UiEvent, UiIpcEventPlugin};
use vmux_profile::ProfileSwitchRequested;
use vmux_window::relaunch::{
    ProcessRelaunchEnv, RelaunchEnvConfig, RelaunchExeRequest, RelaunchExeSpawned,
    RelaunchRequest as WindowRelaunchRequest, RelaunchSet, SpawnedRelaunch,
};

pub struct RelaunchPlugin;

impl Plugin for RelaunchPlugin {
    fn build(&self, app: &mut App) {
        if !app.world().contains_resource::<RelaunchEnvConfig>() {
            app.insert_resource(RelaunchEnvConfig::from(ProcessRelaunchEnv));
        }
        app.add_plugins(UiIpcEventPlugin::<(RelaunchRequest,)>::default())
            .add_message::<RelaunchExeRequest>()
            .add_message::<RelaunchExeSpawned>()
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
            .add_systems(Update, spawn.in_set(RelaunchSet::Spawn))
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

fn spawn(
    mut requests: MessageReader<RelaunchExeRequest>,
    env_config: Res<RelaunchEnvConfig>,
    mut spawned: MessageWriter<RelaunchExeSpawned>,
) -> EcsResult {
    let Some(request) = requests.read().last().cloned() else {
        return Ok(());
    };
    let exe = env::current_exe()
        .context("failed to spawn relauncher: current_exe() is unavailable")
        .error()?;
    SpawnedRelaunch::try_from(WindowRelaunchRequest {
        exe: &exe,
        profile: &request.profile,
        data_dir: env_config.data_dir.as_deref(),
        dyld_library_path: env_config.dyld_library_path.as_deref(),
    })
    .with_context(|| {
        format!(
            "failed to spawn relauncher for profile '{}'",
            request.profile
        )
    })
    .error()?;
    spawned.write(RelaunchExeSpawned {
        profile: request.profile,
        restarting: request.restarting,
    });
    Ok(())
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
