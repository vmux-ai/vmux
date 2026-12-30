use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_contract::layout::surface::WarmPageSpare;
use vmux_ecs::PageMetadata;
use vmux_ecs::page::PrewarmPage;

pub(super) struct BootstrapPlugin;

impl Plugin for BootstrapPlugin {
    fn build(&self, app: &mut App) {
        app.add_systems(Startup, prewarm)
            .add_observer(seed_renderer);
    }
}

fn prewarm(mut commands: Commands) {
    commands.spawn(PrewarmPage::renderer("file://", "Code", 2));
}

fn seed_renderer(
    added: On<Add<WarmPageSpare>>,
    pages: Query<&PageMetadata, Without<vmux_contract::WorkspaceKind>>,
    mut commands: Commands,
) {
    if pages
        .get(added.entity)
        .is_ok_and(|page| page.url == "file://")
    {
        commands.entity(added.entity).insert((
            vmux_contract::WorkspaceKind::Editor,
            vmux_contract::FileUiStateUpdates::default(),
        ));
    }
}
