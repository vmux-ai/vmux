use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_ecs::system::SystemState;
use vmux_ecs::{Active, LastActivatedAt, PrimitivesPlugin};
use vmux_layout::{
    ActivateExternalSurface, CloseExternalSurface, CloseExternalSurfacePane,
    ConfigureExternalSurface, ExternalAppId, ExternalSurfaceBounds, ExternalSurfaceId,
    ExternalSurfaceKind, ExternalSurfacePane, ExternalSurfaceState, Hierarchy, LayoutPlugin,
    MapExternalSurface, Pane, PaneId, PaneSplit, PaneSplitDirection,
    RequestExternalSurfaceFullscreen, SelectRequest, TogglePaneZoom, UnmapExternalSurface,
    UpdateExternalSurfaceAppId, UpdateExternalSurfaceTitle, WorkspaceTab, WorkspaceTabId,
};

struct Harness {
    app: App,
    root: Entity,
}

impl Harness {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((PrimitivesPlugin, LayoutPlugin { runtime: false }));
        let root = app
            .world_mut()
            .spawn((
                Name::new("Workspace"),
                WorkspaceTab,
                WorkspaceTabId("tab-1".into()),
                Active,
            ))
            .id();
        Self { app, root }
    }

    fn drain_configures(&mut self) -> Vec<ConfigureExternalSurface> {
        self.app
            .world_mut()
            .resource_mut::<Messages<ConfigureExternalSurface>>()
            .drain()
            .collect()
    }

    fn drain_closes(&mut self) -> Vec<CloseExternalSurface> {
        self.app
            .world_mut()
            .resource_mut::<Messages<CloseExternalSurface>>()
            .drain()
            .collect()
    }

    fn surface_entity(&mut self, id: ExternalSurfaceId) -> Option<(Entity, Entity)> {
        let mut query = self
            .app
            .world_mut()
            .query::<(Entity, &ExternalSurfaceId, &ExternalSurfacePane)>();
        query
            .iter(self.app.world())
            .find_map(|(entity, candidate, pane)| (*candidate == id).then_some((entity, pane.0)))
    }
}

#[test]
fn external_surfaces_tile_focus_zoom_fullscreen_close_and_unmap_cleanly() {
    let mut harness = Harness::new();
    let bounds_a = ExternalSurfaceBounds {
        x: 0,
        y: 0,
        width: 960,
        height: 1080,
        scale_factor: 2.0,
    };
    let bounds_b = ExternalSurfaceBounds {
        x: 960,
        y: 0,
        width: 960,
        height: 1080,
        scale_factor: 2.0,
    };

    harness.app.world_mut().write_message(MapExternalSurface {
        surface_id: ExternalSurfaceId(1),
        kind: ExternalSurfaceKind::XdgToplevel,
        title: "Alacritty".into(),
        app_id: ExternalAppId("Alacritty".into()),
        parent: harness.root,
        split_direction: None,
        initial_bounds: bounds_a,
        activate: true,
    });
    harness.app.update();

    let (surface_1, pane_1) = harness
        .surface_entity(ExternalSurfaceId(1))
        .expect("surface 1 mapped");
    assert_eq!(
        harness.app.world().get::<PaneId>(pane_1),
        Some(&PaneId("external-surface-1".into()))
    );
    assert_eq!(
        harness.app.world().get::<Name>(pane_1).map(Name::as_str),
        Some("Alacritty")
    );
    assert!(harness.app.world().get::<Active>(pane_1).is_some());
    assert!(harness.app.world().get::<LastActivatedAt>(pane_1).is_some());

    let configures = harness.drain_configures();
    assert_eq!(
        configures,
        vec![ConfigureExternalSurface {
            surface_id: ExternalSurfaceId(1),
            pane: pane_1,
            bounds: bounds_a,
            state: ExternalSurfaceState::Mapped,
            activated: true,
            maximized: false,
            fullscreen: false,
        }]
    );

    harness.app.world_mut().write_message(MapExternalSurface {
        surface_id: ExternalSurfaceId(2),
        kind: ExternalSurfaceKind::XWayland,
        title: "Firefox".into(),
        app_id: ExternalAppId("firefox".into()),
        parent: harness.root,
        split_direction: Some(PaneSplitDirection::Row),
        initial_bounds: bounds_b,
        activate: true,
    });
    harness.app.update();

    let (surface_2, pane_2) = harness
        .surface_entity(ExternalSurfaceId(2))
        .expect("surface 2 mapped");
    assert_eq!(
        harness.app.world().get::<ExternalSurfaceKind>(surface_2),
        Some(&ExternalSurfaceKind::XWayland)
    );
    assert!(harness.app.world().get::<Active>(pane_1).is_none());
    assert!(harness.app.world().get::<Active>(pane_2).is_some());

    let mut hierarchy_state = SystemState::<Hierarchy>::new(harness.app.world_mut());
    let hierarchy = hierarchy_state.get(harness.app.world()).unwrap();
    assert_eq!(
        hierarchy.neighbor_in(harness.root, pane_1, PaneSplitDirection::Row, true),
        Some(pane_2)
    );
    assert_eq!(
        hierarchy.neighbor_in(harness.root, pane_2, PaneSplitDirection::Row, false),
        Some(pane_1)
    );

    let split_entity = harness
        .app
        .world()
        .get::<ChildOf>(pane_1)
        .expect("pane 1 under split")
        .parent();
    assert_eq!(
        harness
            .app
            .world()
            .get::<PaneSplit>(split_entity)
            .map(|split| split.direction),
        Some(PaneSplitDirection::Row)
    );

    let configures = harness.drain_configures();
    assert_eq!(configures.len(), 2);
    assert!(configures.contains(&ConfigureExternalSurface {
        surface_id: ExternalSurfaceId(1),
        pane: pane_1,
        bounds: bounds_a,
        state: ExternalSurfaceState::Mapped,
        activated: false,
        maximized: false,
        fullscreen: false,
    }));
    assert!(configures.contains(&ConfigureExternalSurface {
        surface_id: ExternalSurfaceId(2),
        pane: pane_2,
        bounds: bounds_b,
        state: ExternalSurfaceState::Mapped,
        activated: true,
        maximized: false,
        fullscreen: false,
    }));

    harness.app.update();
    assert!(harness.drain_configures().is_empty());

    harness.app.world_mut().write_message(SelectRequest {
        root: harness.root,
        pane: pane_1,
    });
    harness.app.update();
    let configures = harness.drain_configures();
    assert_eq!(configures.len(), 2);
    assert!(configures.contains(&ConfigureExternalSurface {
        surface_id: ExternalSurfaceId(1),
        pane: pane_1,
        bounds: bounds_a,
        state: ExternalSurfaceState::Mapped,
        activated: true,
        maximized: false,
        fullscreen: false,
    }));
    assert!(configures.contains(&ConfigureExternalSurface {
        surface_id: ExternalSurfaceId(2),
        pane: pane_2,
        bounds: bounds_b,
        state: ExternalSurfaceState::Mapped,
        activated: false,
        maximized: false,
        fullscreen: false,
    }));

    harness
        .app
        .world_mut()
        .write_message(ActivateExternalSurface {
            surface_id: ExternalSurfaceId(2),
        });
    harness.app.update();
    let configures = harness.drain_configures();
    assert!(
        configures
            .iter()
            .any(|item| { item.surface_id == ExternalSurfaceId(2) && item.activated })
    );
    assert!(
        configures
            .iter()
            .any(|item| { item.surface_id == ExternalSurfaceId(1) && !item.activated })
    );

    harness
        .app
        .world_mut()
        .write_message(UpdateExternalSurfaceTitle {
            surface_id: ExternalSurfaceId(1),
            title: "nvim — layout.rs".into(),
        });
    harness
        .app
        .world_mut()
        .write_message(UpdateExternalSurfaceAppId {
            surface_id: ExternalSurfaceId(1),
            app_id: ExternalAppId("org.neovim.Nvim".into()),
        });
    harness.app.update();
    assert_eq!(
        harness.app.world().get::<Name>(surface_1).map(Name::as_str),
        Some("nvim — layout.rs")
    );
    assert_eq!(
        harness.app.world().get::<Name>(pane_1).map(Name::as_str),
        Some("nvim — layout.rs")
    );
    assert_eq!(
        harness.app.world().get::<ExternalAppId>(surface_1),
        Some(&ExternalAppId("org.neovim.Nvim".into()))
    );

    let resized_bounds = ExternalSurfaceBounds {
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
        scale_factor: 2.0,
    };
    harness
        .app
        .world_mut()
        .entity_mut(surface_2)
        .insert(resized_bounds);
    harness
        .app
        .world_mut()
        .write_message(TogglePaneZoom { pane: pane_2 });
    harness.app.update();
    let configures = harness.drain_configures();
    assert_eq!(
        configures,
        vec![ConfigureExternalSurface {
            surface_id: ExternalSurfaceId(2),
            pane: pane_2,
            bounds: resized_bounds,
            state: ExternalSurfaceState::Maximized,
            activated: true,
            maximized: true,
            fullscreen: false,
        }]
    );

    harness
        .app
        .world_mut()
        .write_message(RequestExternalSurfaceFullscreen {
            surface_id: ExternalSurfaceId(2),
            fullscreen: true,
        });
    harness.app.update();
    let configures = harness.drain_configures();
    assert_eq!(
        configures,
        vec![ConfigureExternalSurface {
            surface_id: ExternalSurfaceId(2),
            pane: pane_2,
            bounds: resized_bounds,
            state: ExternalSurfaceState::Fullscreen,
            activated: true,
            maximized: false,
            fullscreen: true,
        }]
    );

    harness
        .app
        .world_mut()
        .write_message(RequestExternalSurfaceFullscreen {
            surface_id: ExternalSurfaceId(2),
            fullscreen: false,
        });
    harness.app.update();
    let configures = harness.drain_configures();
    assert_eq!(
        configures,
        vec![ConfigureExternalSurface {
            surface_id: ExternalSurfaceId(2),
            pane: pane_2,
            bounds: resized_bounds,
            state: ExternalSurfaceState::Maximized,
            activated: true,
            maximized: true,
            fullscreen: false,
        }]
    );

    harness
        .app
        .world_mut()
        .write_message(TogglePaneZoom { pane: pane_2 });
    harness.app.update();
    let configures = harness.drain_configures();
    assert_eq!(
        configures,
        vec![ConfigureExternalSurface {
            surface_id: ExternalSurfaceId(2),
            pane: pane_2,
            bounds: resized_bounds,
            state: ExternalSurfaceState::Mapped,
            activated: true,
            maximized: false,
            fullscreen: false,
        }]
    );

    harness
        .app
        .world_mut()
        .write_message(CloseExternalSurfacePane { pane: pane_2 });
    harness.app.update();
    assert_eq!(
        harness.app.world().get::<ExternalSurfaceState>(surface_2),
        Some(&ExternalSurfaceState::Closing)
    );
    assert_eq!(
        harness.drain_closes(),
        vec![CloseExternalSurface {
            surface_id: ExternalSurfaceId(2),
            pane: pane_2,
        }]
    );
    assert!(harness.drain_configures().is_empty());

    harness.app.world_mut().write_message(UnmapExternalSurface {
        surface_id: ExternalSurfaceId(2),
    });
    harness.app.update();
    assert!(harness.app.world().get_entity(surface_2).is_err());
    assert!(harness.app.world().get_entity(pane_2).is_err());
    assert!(harness.app.world().get_entity(split_entity).is_err());
    assert_eq!(
        harness
            .app
            .world()
            .get::<ChildOf>(pane_1)
            .map(ChildOf::parent),
        Some(harness.root)
    );

    harness.app.world_mut().write_message(UnmapExternalSurface {
        surface_id: ExternalSurfaceId(1),
    });
    harness.app.update();
    assert!(harness.app.world().get_entity(surface_1).is_err());
    assert!(harness.app.world().get_entity(pane_1).is_err());

    let mut remaining_surfaces = harness.app.world_mut().query::<&ExternalSurfaceId>();
    assert_eq!(remaining_surfaces.iter(harness.app.world()).count(), 0);
    let mut remaining_panes = harness.app.world_mut().query::<&Pane>();
    assert_eq!(remaining_panes.iter(harness.app.world()).count(), 0);
}

#[test]
fn despawning_hosted_pane_emits_close_and_selecting_native_pane_deactivates_surface() {
    let mut harness = Harness::new();
    let native_pane = harness
        .app
        .world_mut()
        .spawn((Pane, PaneId("terminal-1".into()), ChildOf(harness.root)))
        .id();

    harness.app.world_mut().write_message(MapExternalSurface {
        surface_id: ExternalSurfaceId(42),
        kind: ExternalSurfaceKind::XdgToplevel,
        title: "Foot".into(),
        app_id: ExternalAppId("foot".into()),
        parent: harness.root,
        split_direction: Some(PaneSplitDirection::Column),
        initial_bounds: ExternalSurfaceBounds {
            x: 0,
            y: 400,
            width: 1200,
            height: 400,
            scale_factor: 1.0,
        },
        activate: true,
    });
    harness.app.update();
    let (surface, pane) = harness
        .surface_entity(ExternalSurfaceId(42))
        .expect("surface 42 mapped");
    let _ = harness.drain_configures();

    harness.app.world_mut().write_message(SelectRequest {
        root: harness.root,
        pane: native_pane,
    });
    harness.app.update();
    let configures = harness.drain_configures();
    assert_eq!(configures.len(), 1);
    assert_eq!(configures[0].surface_id, ExternalSurfaceId(42));
    assert!(!configures[0].activated);

    harness.app.world_mut().despawn(pane);
    harness.app.update();
    assert_eq!(
        harness.drain_closes(),
        vec![CloseExternalSurface {
            surface_id: ExternalSurfaceId(42),
            pane,
        }]
    );
    assert_eq!(
        harness.app.world().get::<ExternalSurfaceState>(surface),
        Some(&ExternalSurfaceState::Closing)
    );

    harness.app.world_mut().write_message(UnmapExternalSurface {
        surface_id: ExternalSurfaceId(42),
    });
    harness.app.update();
    assert!(harness.app.world().get_entity(surface).is_err());
    assert!(harness.drain_closes().is_empty());
}

#[test]
fn same_frame_multi_map_tiles_and_ignores_duplicate_ids_and_dead_parents() {
    let mut harness = Harness::new();
    let dead_parent = harness.app.world_mut().spawn_empty().id();
    harness.app.world_mut().despawn(dead_parent);

    for (id, parent) in [
        (ExternalSurfaceId(10), harness.root),
        (ExternalSurfaceId(10), harness.root),
        (ExternalSurfaceId(11), harness.root),
        (ExternalSurfaceId(12), dead_parent),
    ] {
        harness.app.world_mut().write_message(MapExternalSurface {
            surface_id: id,
            kind: ExternalSurfaceKind::XdgToplevel,
            title: format!("App {}", id.0),
            app_id: ExternalAppId(format!("app.{}", id.0)),
            parent,
            split_direction: Some(PaneSplitDirection::Row),
            initial_bounds: ExternalSurfaceBounds {
                x: 0,
                y: 0,
                width: 640,
                height: 480,
                scale_factor: 1.0,
            },
            activate: false,
        });
    }
    harness.app.update();

    let (_, pane_10) = harness
        .surface_entity(ExternalSurfaceId(10))
        .expect("surface 10 mapped");
    let (_, pane_11) = harness
        .surface_entity(ExternalSurfaceId(11))
        .expect("surface 11 mapped");
    assert!(harness.surface_entity(ExternalSurfaceId(12)).is_none());

    let mut hierarchy_state = SystemState::<Hierarchy>::new(harness.app.world_mut());
    let hierarchy = hierarchy_state.get(harness.app.world()).unwrap();
    assert_eq!(
        hierarchy.neighbor_in(harness.root, pane_10, PaneSplitDirection::Row, true),
        Some(pane_11)
    );
}
