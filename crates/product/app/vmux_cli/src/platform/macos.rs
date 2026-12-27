use std::io;
use std::process::Command;

use bevy_app::{App, Plugin, Update};
use bevy_ecs::prelude::*;
use vmux_ecs::cli::{CliInvocation, CliOutcome};

pub(crate) struct PlatformCliPlugin;

impl Plugin for PlatformCliPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Update, open_app);
    }
}

fn open_app(
    invocations: Query<(Entity, &CliInvocation), Added<CliInvocation>>,
    mut commands: Commands,
) {
    for (entity, invocation) in &invocations {
        if invocation.command != "app.open" {
            continue;
        }
        let result = match Command::new("open").arg("-a").arg("Vmux").status() {
            Ok(status) if status.success() => Ok(()),
            Ok(status) => Err(io::Error::other(format!(
                "open -a Vmux exited with {status}"
            ))),
            Err(error) => Err(error),
        };
        commands.entity(entity).insert(CliOutcome::from(result));
    }
}
