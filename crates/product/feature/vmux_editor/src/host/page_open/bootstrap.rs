use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::PageMetadata;

pub(super) struct BootstrapPlugin;

impl Plugin for BootstrapPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, prewarm)
            .add_observer(seed_renderer);
    }
}

fn prewarm(mut commands: Commands) {
    commands.spawn(vmux_ecs::page::PrewarmPage::renderer("file://", "Code", 2));
}

fn seed_renderer(
    added: On<Add<vmux_ecs::layout::surface::WarmPageSpare>>,
    pages: Query<&PageMetadata, Without<vmux_ecs::WorkspaceKind>>,
    mut commands: Commands,
) {
    if pages
        .get(added.entity)
        .is_ok_and(|page| page.url == "file://")
    {
        commands.entity(added.entity).insert((
            vmux_ecs::WorkspaceKind::Editor,
            vmux_ecs::FileUiStateUpdates::default(),
        ));
    }
}
