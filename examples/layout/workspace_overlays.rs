use bevy_app::App;
use bevy_ecs::prelude::*;
use bevy_math::Vec2;
use vmux_app::VmuxPlugin;
use vmux_app::prelude::*;

fn main() {
    // Exercise workspace tabs, docked side panels, and stacked blocking/non-blocking overlays.
    let mut app = App::new();
    app.add_plugins(VmuxPlugin::builder().layout(true).build());
    let root = app
        .world_mut()
        .spawn((Name::new("Workspace"), OverlayViewport::default()))
        .id();
    let main_tab = app
        .world_mut()
        .spawn((WorkspaceTab, WorkspaceTabId("main".into()), ChildOf(root)))
        .id();
    let logs_tab = app
        .world_mut()
        .spawn((WorkspaceTab, WorkspaceTabId("logs".into()), ChildOf(root)))
        .id();
    let inspector = app
        .world_mut()
        .spawn((
            SidePanel,
            SidePanelEdge::Right,
            SidePanelMode::Docked,
            SidePanelOpen(false),
            SidePanelSize::default(),
            ChildOf(root),
        ))
        .id();
    let palette = app
        .world_mut()
        .spawn((
            Overlay,
            OverlayId("command-palette".into()),
            OverlayOpen(false),
            OverlayPlacement::Viewport {
                anchor: ViewportAnchor::Top,
                inset: OverlayInset::default(),
            },
            OverlaySize::default(),
            OverlayBehavior::default(),
            ChildOf(root),
        ))
        .id();
    let note = app
        .world_mut()
        .spawn((
            Overlay,
            OverlayId("quick-note".into()),
            OverlayOpen(false),
            OverlayPlacement::At {
                x: 920.0,
                y: 420.0,
                anchor: ViewportAnchor::TopLeft,
            },
            OverlaySize {
                width: 320.0,
                height: 220.0,
            },
            OverlayBehavior {
                blocking: false,
                ..Default::default()
            },
            ChildOf(root),
        ))
        .id();

    // Switch tab, open and resize the side panel, and open both overlays.
    let world = app.world_mut();
    world.write_message(SelectWorkspaceTab {
        root,
        tab: logs_tab,
    });
    world.write_message(ToggleSidePanel { panel: inspector });
    world.write_message(ResizeSidePanel {
        panel: inspector,
        size: 360.0,
    });
    world.write_message(OpenOverlay {
        overlay: palette,
        previous_focus: Some(main_tab),
    });
    world.write_message(OpenOverlay {
        overlay: note,
        previous_focus: Some(palette),
    });
    app.update();

    let p = app.world().get::<OverlayBounds>(palette).unwrap();
    let n = app.world().get::<OverlayBounds>(note).unwrap();
    println!(
        "panel={} palette=({},{}) note=({},{})",
        app.world().get::<SidePanelSize>(inspector).unwrap().current,
        p.x,
        p.y,
        n.x,
        n.y,
    );

    // Clicking outside dismisses the top non-blocking note while leaving the palette open.
    app.world_mut().write_message(DismissOutsideOverlay {
        point: Vec2::new(10.0, 10.0),
    });
    app.update();
    assert!(!app.world().get::<OverlayOpen>(note).unwrap().0);
    assert!(app.world().get::<OverlayOpen>(palette).unwrap().0);
}
