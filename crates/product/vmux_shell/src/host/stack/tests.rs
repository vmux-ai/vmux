use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use vmux_ecs::LastActivatedAt;
use vmux_ecs::{Active, PageOpenRequest};

use crate::LauncherDismissRequest;
use crate::active_pane::ActiveStack;
use crate::pane::Pane;
use crate::settings::{
    FocusRingSettings, LayoutSettings, PaneSettings, SideSheetSettings, WindowSettings,
};
use crate::tab::{CloseTabRequest, Tab};

use super::close::ClosePlugin;
use super::{ClosePhase, CloseStackSet, OpenRequest, Stack, open};

mod close;
mod close_pane;
mod navigation;
mod open;

#[derive(Resource, Default)]
struct CollectedSpawns(Vec<PageOpenRequest>);

fn collect_spawn_requests(
    mut reader: MessageReader<PageOpenRequest>,
    mut collected: ResMut<CollectedSpawns>,
) {
    for req in reader.read() {
        collected.0.push(req.clone());
    }
}

fn test_settings() -> LayoutSettings {
    LayoutSettings {
        radius: 0.0,
        window: WindowSettings { padding: 0.0 },
        pane: PaneSettings::default(),
        side_sheet: SideSheetSettings::default(),
        focus_ring: FocusRingSettings::default(),
    }
}

fn close_request_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        ClosePlugin,
    ))
    .add_message::<CloseTabRequest>()
    .add_message::<PageOpenRequest>()
    .add_message::<LauncherDismissRequest>();
    app
}

fn focused(app: &mut App) -> ActiveStack {
    let world = app.world_mut();
    let mut query = world.query::<&ActiveStack>();
    *query.single(world).unwrap()
}

fn build_app_with_collector() -> App {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_ecs::PrimitivesPlugin,
        ClosePlugin,
    ))
    .add_message::<OpenRequest>()
    .add_message::<CloseTabRequest>()
    .add_message::<PageOpenRequest>()
    .add_message::<LauncherDismissRequest>()
    .init_resource::<CollectedSpawns>()
    .add_systems(
        Update,
        (
            open.before(ClosePhase),
            collect_spawn_requests.after(CloseStackSet),
        ),
    );
    app.world_mut().spawn(test_settings());
    app
}

fn build_hierarchy(app: &mut App, startup_url: &str) -> (Entity, Entity, Entity) {
    let space = app
        .world_mut()
        .spawn((
            crate::space::Space,
            crate::space::CurrentSpace,
            Active,
            vmux_contract::EffectiveStartupUrl(startup_url.to_string()),
        ))
        .id();
    let tab = app
        .world_mut()
        .spawn((
            Tab::default(),
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(space),
        ))
        .id();
    let pane = app
        .world_mut()
        .spawn((
            Pane,
            LastActivatedAt(vmux_ecs::UnixMillis::now().0),
            ChildOf(tab),
        ))
        .id();
    let stack = app.world_mut().spawn((
        Stack::default(),
        LastActivatedAt(vmux_ecs::UnixMillis::now().0),
        ChildOf(pane),
    ));
    (tab, pane, stack.id())
}
