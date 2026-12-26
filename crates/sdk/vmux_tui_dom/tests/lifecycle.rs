#![cfg(feature = "dom")]

use bevy_app::App;
use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_ecs::UiSurface;
use vmux_tui_dom::prelude::*;
use vmux_tui_dom::{CellGrid, GridLayout, TuiDomStore, TuiSession};

#[component]
fn FirstPage() -> Element {
    rsx! {
        View {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            Text { text: "ALPHA_VIEW".to_string() }
        }
    }
}

#[component]
fn SecondPage() -> Element {
    rsx! {
        View {
            width: Val::Percent(100.0),
            height: Val::Percent(100.0),
            Text { text: "BETA_VIEW".to_string() }
        }
    }
}

fn render_text(app: &mut App) -> String {
    let world = app.world_mut();
    let grid = world
        .query_filtered::<&CellGrid, With<TuiSession>>()
        .single(world)
        .expect("tui session grid");
    GridLayout::for_grid(grid).plain_text(grid)
}

#[test]
fn replacing_tui_page_discards_previous_dom_and_mounts_replacement() {
    let mut app = App::new();
    app.add_plugins(TuiPlugin::headless(30, 6));
    let entity = app
        .world_mut()
        .spawn((
            UiSurface::new("vmux://swap/", "Swap", &[]),
            TuiPage::new(FirstPage),
        ))
        .id();
    app.update();
    app.update();
    let initial = render_text(&mut app);
    assert!(initial.contains("ALPHA_VIEW"), "initial:\n{initial}");

    app.world_mut()
        .entity_mut(entity)
        .insert(TuiPage::new(SecondPage));
    app.update();
    app.update();
    let replaced = render_text(&mut app);
    assert!(replaced.contains("BETA_VIEW"), "replaced:\n{replaced}");
    assert!(!replaced.contains("ALPHA_VIEW"), "stale:\n{replaced}");
}

#[test]
fn replacing_tui_page_registration_discards_stale_entry_and_registers_new_component() {
    let mut app = App::new();
    app.add_plugins(TuiPlugin::headless(30, 6));
    let entity = app
        .world_mut()
        .spawn(TuiPageRegistration::page("vmux://first/", FirstPage))
        .id();
    app.world_mut().flush();
    assert!(
        app.world()
            .non_send::<TuiDomStore>()
            .registration(entity)
            .is_some()
    );

    app.world_mut()
        .entity_mut(entity)
        .insert(TuiPageRegistration {
            url: "vmux://raw/",
            owns_subtree: false,
        });
    assert!(
        app.world()
            .non_send::<TuiDomStore>()
            .registration(entity)
            .is_none()
    );

    app.world_mut()
        .entity_mut(entity)
        .insert(TuiPageRegistration::page("vmux://second/", SecondPage));
    app.world_mut().flush();
    assert!(
        app.world()
            .non_send::<TuiDomStore>()
            .registration(entity)
            .is_some()
    );

    app.world_mut().entity_mut(entity).despawn();
    assert!(
        app.world()
            .non_send::<TuiDomStore>()
            .registration(entity)
            .is_none()
    );
}
