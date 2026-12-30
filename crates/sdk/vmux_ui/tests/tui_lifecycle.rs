#![cfg(feature = "tui")]

use bevy_app::App;
use bevy_ecs::prelude::*;
use dioxus::prelude::*;
use vmux_ecs::UiSurface;
use vmux_ui::tui::prelude::*;
use vmux_ui::tui::{CellGrid, TuiDomStore, TuiSession};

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
    String::from(grid)
}

#[test]
fn replacing_tui_page_discards_previous_dom_and_mounts_replacement() {
    let mut app = App::new();
    app.add_plugins(TuiPlugin::headless(30, 6));
    let entity = app
        .world_mut()
        .spawn((
            UiSurface::new("vmux://swap/", "Swap", &[]),
            (TuiPage::default(), TuiPageMount(FirstPage as fn() -> _)),
        ))
        .id();
    app.update();
    app.update();
    let initial = render_text(&mut app);
    assert!(initial.contains("ALPHA_VIEW"), "initial:\n{initial}");

    app.world_mut()
        .entity_mut(entity)
        .insert((TuiPage::default(), TuiPageMount(SecondPage as fn() -> _)));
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
        .spawn((
            TuiPageRegistration {
                url: "vmux://first/",
                owns_subtree: false,
            },
            TuiPageRegistrationMount(FirstPage as fn() -> _),
        ))
        .id();
    app.world_mut().flush();
    assert!(
        app.world()
            .non_send::<TuiDomStore>()
            .registrations
            .get(&entity)
            .copied()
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
            .registrations
            .get(&entity)
            .copied()
            .is_none()
    );

    app.world_mut().entity_mut(entity).insert((
        TuiPageRegistration {
            url: "vmux://second/",
            owns_subtree: false,
        },
        TuiPageRegistrationMount(SecondPage as fn() -> _),
    ));
    app.world_mut().flush();
    assert!(
        app.world()
            .non_send::<TuiDomStore>()
            .registrations
            .get(&entity)
            .copied()
            .is_some()
    );

    app.world_mut().entity_mut(entity).despawn();
    assert!(
        app.world()
            .non_send::<TuiDomStore>()
            .registrations
            .get(&entity)
            .copied()
            .is_none()
    );
}
