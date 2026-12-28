use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::system::{Command, SystemState};
use vmux_app::VmuxEcsPlugin;
use vmux_app::ecs::LastActivatedAt;
use vmux_app::layout::LayoutPlugin;
use vmux_app::layout::{
    Hierarchy, Pane, PaneId, PaneSplit, PaneSplitDirection, PaneStore, SelectRequest, StorePlugin,
};
use vmux_app::store::{LoadWorldSnapshot, Save, SaveWorldSnapshot, Types};

#[test]
fn a_public_pane_plugin_selects_current_scoped_leaves_without_a_host() {
    let mut app = App::new();
    app.add_plugins((VmuxEcsPlugin, LayoutPlugin::default()));
    let root = app.world_mut().spawn(Name::new("Application root")).id();
    let other = app.world_mut().spawn(Name::new("Other root")).id();
    let split = app
        .world_mut()
        .spawn((
            Pane,
            PaneSplit {
                direction: PaneSplitDirection::Row,
            },
            ChildOf(root),
        ))
        .id();
    let first = app
        .world_mut()
        .spawn((Pane, PaneId("shared".into()), ChildOf(split)))
        .id();
    let second = app
        .world_mut()
        .spawn((Pane, PaneId("second".into()), ChildOf(split)))
        .id();
    let foreign = app
        .world_mut()
        .spawn((Pane, PaneId("shared".into()), ChildOf(other)))
        .id();
    app.world_mut()
        .write_message(SelectRequest { root, pane: second });
    app.world_mut().write_message(SelectRequest {
        root,
        pane: foreign,
    });
    app.update();
    assert!(app.world().get::<LastActivatedAt>(second).is_some());
    assert!(app.world().get::<LastActivatedAt>(foreign).is_none());
    assert!(app.world().get::<Save>(first).is_none());
    let mut state = SystemState::<Hierarchy>::new(app.world_mut());
    let hierarchy = state.get(app.world()).unwrap();
    assert_eq!(
        hierarchy.neighbor_in(root, second, PaneSplitDirection::Row, false),
        Some(first)
    );
}

#[test]
fn opt_in_pane_store_restores_the_historical_components_and_topology() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("panes.ron");
    let mut app = App::new();
    app.add_plugins((
        VmuxEcsPlugin,
        LayoutPlugin::default(),
        bevy_app::TaskPoolPlugin::default(),
        bevy_asset::AssetPlugin::default(),
        StorePlugin,
    ));
    let root = app
        .world_mut()
        .spawn((
            Pane,
            PaneId("root".into()),
            PaneSplit {
                direction: PaneSplitDirection::Column,
            },
        ))
        .id();
    app.world_mut()
        .spawn((Pane, PaneId("leaf".into()), ChildOf(root)));
    let filter = app
        .world()
        .iter_entities()
        .find_map(|entity| entity.get::<Types<PaneStore>>())
        .unwrap()
        .filter
        .clone();
    SaveWorldSnapshot::<With<Pane>>::from((path.clone(), filter))
        .apply(app.world_mut())
        .unwrap();
    app.update();
    let mut restored = App::new();
    restored.add_plugins((
        VmuxEcsPlugin,
        LayoutPlugin::default(),
        bevy_app::TaskPoolPlugin::default(),
        bevy_asset::AssetPlugin::default(),
        StorePlugin,
    ));
    LoadWorldSnapshot::<With<Save>>::from(path)
        .apply(restored.world_mut())
        .unwrap();
    restored.update();
    let mut query = restored
        .world_mut()
        .query::<(Entity, &PaneId, Option<&PaneSplit>, Option<&ChildOf>)>();
    let mut parent = None;
    let mut leaf_parent = None;
    for (entity, id, split, owner) in query.iter(restored.world()) {
        if id.0 == "root" {
            assert_eq!(split.unwrap().direction, PaneSplitDirection::Column);
            parent = Some(entity);
        } else if id.0 == "leaf" {
            leaf_parent = owner.map(ChildOf::parent);
        }
    }
    assert_eq!(leaf_parent.unwrap(), parent.unwrap());
}
