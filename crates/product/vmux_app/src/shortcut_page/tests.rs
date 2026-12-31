use bevy_app::{App, TaskPoolPlugin, Update};
use bevy_ecs::prelude::*;
use vmux_contract::{PageNavigation, PageOpenTask};
use vmux_ecs::page::{HostedPage, HostsPage, PagePlugin};
use vmux_ecs::time::TimePlugin;
use vmux_ecs::{PageMetadata, PageOpenId, PageOpenSet, UiIpcPlugin};
use vmux_manifest::RegistryPlugin;
use vmux_manifest::manifest::ManifestPlugin;
use vmux_shortcut::{CatalogView, ShortcutPlugin};

use super::{ShortcutPagePlugin, ShortcutsPage};
use crate::plugin::Feature;

#[test]
fn page_open_spawns_shortcuts_view() {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        TimePlugin,
        UiIpcPlugin,
        PagePlugin,
        RegistryPlugin,
        ManifestPlugin::new(Feature::MANIFEST),
        ShortcutPlugin::default(),
        ShortcutPagePlugin,
    ));

    let hosted = app
        .world_mut()
        .query::<&HostedPage>()
        .iter(app.world())
        .find(|page| page.url == ShortcutsPage::url())
        .expect("shortcuts hosted page registered");
    assert_eq!(hosted.title, "Keyboard Shortcuts");

    let stack = app.world_mut().spawn_empty().id();
    app.world_mut().spawn((
        HostsPage,
        PageMetadata {
            url: ShortcutsPage::url().to_string(),
            title: "Keyboard Shortcuts".to_string(),
            ..Default::default()
        },
        ChildOf(stack),
    ));
    app.update();

    let title = app
        .world_mut()
        .query_filtered::<&PageMetadata, With<CatalogView>>()
        .single(app.world())
        .expect("shortcuts webview tagged")
        .title
        .clone();
    assert_eq!(title, "Keyboard Shortcuts");
}

#[test]
fn old_cheatsheet_urls_open_the_shortcuts_page() {
    let mut app = App::new();
    app.add_plugins((
        TaskPoolPlugin::default(),
        TimePlugin,
        UiIpcPlugin,
        PagePlugin,
        RegistryPlugin,
        ManifestPlugin::new(Feature::MANIFEST),
        ShortcutPlugin::default(),
        ShortcutPagePlugin,
    ));
    let navigation = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation(navigation)).id();
    let mut spawned = false;
    app.add_systems(
        Update,
        (move |mut commands: Commands| {
            if !spawned {
                spawned = true;
                commands.spawn(PageOpenTask {
                    id: navigation,
                    stack,
                    url: "vmux://cheatsheet/".to_string(),
                    request_id: None,
                });
            }
        })
        .in_set(PageOpenSet::ResolveTarget),
    );

    app.update();

    let task = app
        .world_mut()
        .query::<&PageOpenTask>()
        .single(app.world())
        .expect("normalized PageOpenTask");
    assert_eq!(task.url, ShortcutsPage::url());
}
