use crate::Terminal;
use crate::launch::TerminalLaunch;
use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::{CascadeRemovePlugin, DomainSet, PipelinePlugin};
use vmux_manifest::command::CommandBarWorkDirectory;

pub struct SnapshotPlugin;

impl bevy_app::Plugin for SnapshotPlugin {
    fn build(&self, app: &mut App) {
        app.add_plugins((
            PipelinePlugin,
            CascadeRemovePlugin::<TerminalLaunch, CommandBarWorkDirectory>::default(),
        ))
        .add_systems(Update, sync_work_directories.in_set(DomainSet::Command));
    }
}

fn sync_work_directories(
    changed: Populated<(Entity, &TerminalLaunch), (With<Terminal>, Changed<TerminalLaunch>)>,
    mut commands: Commands,
) {
    for (entity, launch) in &changed {
        commands
            .entity(entity)
            .insert(CommandBarWorkDirectory(launch.cwd.clone()));
    }
}
