use std::io;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliResult};
use vmux_feature::manifest::FeaturePlugin;

use crate::browser::Open;
use crate::command::CliRuntimePlugin;

#[vmux_feature::manifest("feature.ron", gen(cli))]
pub(crate) struct Feature;

pub struct CliPlugin;

impl Plugin for CliPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            FeaturePlugin::<Feature>::default(),
            vmux_app::VmuxPlugin::builder().cli().build(),
        ));
        #[cfg(feature = "dx")]
        app.add_plugins((vmux_dx::DxPlugin, crate::ProductDxPlugin));
        app.add_plugins((
            crate::agent::AgentCliPlugin,
            vmux_tui::TuiPlugin,
            CliRuntimePlugin,
        ))
        .add_systems(Update, (open, browse));
    }
}

fn open(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if vmux_ecs::cli::CliInvocationOps(invocation).is("app.open") {
            #[cfg(target_os = "macos")]
            let result = match std::process::Command::new("open")
                .arg("-a")
                .arg("Vmux")
                .status()
            {
                Ok(status) if status.success() => Ok(()),
                Ok(status) => Err(io::Error::other(format!(
                    "open -a Vmux exited with {status}"
                ))),
                Err(error) => Err(error),
            };
            #[cfg(not(target_os = "macos"))]
            let result: io::Result<()> = Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "launching the Vmux app is not supported on this platform yet",
            ));
            commands.entity(entity).insert(CliResult::from(result));
        }
    }
}

fn browse(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if !vmux_ecs::cli::CliInvocationOps(invocation).is("browser.open") {
            continue;
        }
        let result = Open::try_from(invocation)
            .and_then(|request| request.send(&vmux_ecs::profile::ServicePaths::current().socket()));
        commands.entity(entity).insert(CliResult(result));
    }
}
