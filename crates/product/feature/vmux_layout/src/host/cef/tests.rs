use super::*;
use bevy::ecs::system::Commands;
use bevy_cef::core::prelude::WebviewCefStateEvent;
use bevy_cef::prelude::Browsers;
use vmux_api::{BinEvent, BuiltinIcon, PageIcon, UiEventPermissions};
use vmux_ecs::{CreatedAt, LastVisitedAt, PageMetadata, PrimitivesPlugin, Url, VisitCount};

fn vmux_meta() -> PageMetadata {
    PageMetadata {
        url: "vmux://history/".into(),
        title: "History".into(),
        icon: PageIcon::None,
        bg_color: None,
    }
}

fn external_meta() -> PageMetadata {
    PageMetadata {
        url: "https://example.com".into(),
        title: "old".into(),
        icon: PageIcon::None,
        bg_color: None,
    }
}

fn ev(title: Option<&str>, favicon: Option<&str>, url: Option<&str>) -> WebviewCefStateEvent {
    WebviewCefStateEvent {
        webview: Entity::PLACEHOLDER,
        url: url.map(str::to_string),
        title: title.map(str::to_string),
        favicon_url: favicon.map(str::to_string),
    }
}

#[test]
fn vmux_url_preserves_title_against_cef_update() {
    let mut meta = vmux_meta();
    CefMetadataUpdate {
        reports_title: false,
    }
    .apply(&mut meta, ev(Some("vmux history POC"), None, None));
    assert_eq!(meta.title, "History");
}

#[test]
fn vmux_acp_url_accepts_dynamic_title_only() {
    for url in ["vmux://sessions/codex", "vmux://agent/codex"] {
        let mut meta = PageMetadata {
            url: url.into(),
            title: "Codex".into(),
            icon: PageIcon::Builtin(BuiltinIcon::Sparkles),
            bg_color: None,
        };
        CefMetadataUpdate {
            reports_title: true,
        }
        .apply(
            &mut meta,
            ev(
                Some("● Codex"),
                Some("https://example.com/favicon.ico"),
                None,
            ),
        );
        assert_eq!(meta.title, "● Codex", "{url}");
        assert_eq!(meta.url, url);
        assert_eq!(meta.icon, PageIcon::Builtin(BuiltinIcon::Sparkles), "{url}");
    }
}

#[test]
fn vmux_url_preserves_favicon_against_cef_update() {
    let mut meta = vmux_meta();
    CefMetadataUpdate {
        reports_title: false,
    }
    .apply(&mut meta, ev(None, Some("https://x/fav.ico"), None));
    assert_eq!(meta.icon, PageIcon::None);
}

#[test]
fn vmux_url_preserves_url_when_cef_reports_same_vmux_url() {
    let mut meta = vmux_meta();
    CefMetadataUpdate {
        reports_title: false,
    }
    .apply(&mut meta, ev(None, None, Some("vmux://history/")));
    assert_eq!(meta.url, "vmux://history/");
    assert_eq!(meta.title, "History");
}

#[test]
fn vmux_url_updates_when_cef_navigates_to_external_url() {
    let mut meta = vmux_meta();
    CefMetadataUpdate {
        reports_title: false,
    }
    .apply(&mut meta, ev(None, None, Some("https://anthropic.com")));
    assert_eq!(meta.url, "https://anthropic.com");
}

#[test]
fn after_navigation_away_subsequent_title_updates_apply() {
    let mut meta = vmux_meta();
    let update = CefMetadataUpdate {
        reports_title: false,
    };
    update.apply(&mut meta, ev(None, None, Some("https://anthropic.com")));
    update.apply(&mut meta, ev(Some("Frontier AI"), None, None));
    assert_eq!(meta.title, "Frontier AI");
}

#[test]
fn external_url_accepts_title_update() {
    let mut meta = external_meta();
    CefMetadataUpdate {
        reports_title: false,
    }
    .apply(&mut meta, ev(Some("New Title"), None, None));
    assert_eq!(meta.title, "New Title");
}

#[test]
fn external_url_accepts_favicon_update() {
    let mut meta = external_meta();
    CefMetadataUpdate {
        reports_title: false,
    }
    .apply(&mut meta, ev(None, Some("https://x/fav.ico"), None));
    assert_eq!(meta.icon, PageIcon::Favicon("https://x/fav.ico".into()));
}

#[test]
fn external_url_url_change_clears_favicon() {
    let mut meta = PageMetadata {
        url: "https://example.com".into(),
        title: "Old".into(),
        icon: PageIcon::Favicon("https://example.com/fav.ico".into()),
        bg_color: None,
    };
    CefMetadataUpdate {
        reports_title: false,
    }
    .apply(&mut meta, ev(None, None, Some("https://other.com")));
    assert_eq!(meta.url, "https://other.com");
    assert_eq!(meta.icon, PageIcon::None);
}

#[derive(Resource, Default)]
struct DeliveredLayoutStates(usize);

fn build_test_page(mut commands: Commands) {
    commands.spawn(Browser::new_with_title(
        "https://example.com",
        "https://example.com",
    ));
}

fn record(trigger: On<vmux_ecs::UiEmitEvent>, mut delivered: ResMut<DeliveredLayoutStates>) {
    if trigger.event().id != crate::state::LayoutUiState::id() {
        return;
    }
    trigger.event().receipt.mark_delivered();
    delivered.0 += 1;
}

#[test]
fn layout_surface_delivers_state_through_its_authoritative_channel() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::UiIpcPlugin,
        vmux_ecs::UiStatePlugin::<crate::state::LayoutUiState>::default(),
    ))
    .init_resource::<DeliveredLayoutStates>()
    .add_observer(record);
    let entity = app
        .world_mut()
        .spawn(LayoutCef::bundle(Entity::PLACEHOLDER))
        .id();
    app.world_mut().entity_mut(entity).insert((
        vmux_ecs::UiIpcGeneration(1),
        vmux_ecs::UiIpcNavigationRevision(1),
        vmux_ecs::UiIpcEpoch(1),
        vmux_ecs::UiIpcReady,
    ));
    app.world_mut().spawn(UiEventPermissions {
        url: "vmux://layout/",
        owns_subtree: false,
        permissions: &[crate::state::LayoutUiState::PERMISSION],
    });
    let mut browsers = Browsers::default();
    browsers.set_externally_hosted(entity);
    app.world_mut().insert_non_send(browsers);
    app.world_mut().trigger(
        vmux_ecs::UiStateWrite::<crate::state::LayoutUiState>::from_event(
            entity,
            &crate::state::LayoutUiStatePatch::default(),
        ),
    );

    app.update();

    assert_eq!(app.world().resource::<DeliveredLayoutStates>().0, 1);
}

#[test]
fn page_cef_uses_opaque_dark_initial_background() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_systems(Startup, build_test_page);
    app.update();

    let page = app
        .world_mut()
        .query_filtered::<Entity, (With<Browser>, Without<LayoutCef>)>()
        .single(app.world())
        .expect("page CEF");

    assert!(
        app.world()
            .get::<WebviewOpaqueWindowedBackground>(page)
            .is_some()
    );
}

#[test]
fn page_cef_allows_native_first_responder() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_systems(Startup, build_test_page);
    app.update();

    let page = app
        .world_mut()
        .query_filtered::<Entity, (With<Browser>, Without<LayoutCef>)>()
        .single(app.world())
        .expect("page CEF");

    assert!(
        app.world()
            .get::<WebviewWindowedNativeFocus>(page)
            .is_some(),
        "windowed web pages must allow native first-responder so they are typeable without a click"
    );
}

#[test]
fn updates_matching_url_meta() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(PrimitivesPlugin)
        .add_systems(Update, mirror_metadata_to_url);

    app.world_mut().spawn((
        Url,
        PageMetadata {
            url: "https://example.com".into(),
            ..default()
        },
        VisitCount(1),
        LastVisitedAt(0),
        CreatedAt(0),
    ));

    app.world_mut().spawn(PageMetadata {
        url: "https://example.com".into(),
        title: "Example".into(),
        icon: PageIcon::Favicon("https://example.com/fav.ico".into()),
        bg_color: None,
    });

    app.update();

    let url_meta = app
        .world_mut()
        .query_filtered::<&PageMetadata, With<Url>>()
        .iter(app.world())
        .next()
        .unwrap();
    assert_eq!(url_meta.title, "Example");
    assert_eq!(
        url_meta.icon,
        PageIcon::Favicon("https://example.com/fav.ico".into())
    );
}

#[test]
fn skips_empty_tab_url() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_plugins(PrimitivesPlugin)
        .add_systems(Update, mirror_metadata_to_url);

    app.world_mut().spawn((
        Url,
        PageMetadata {
            url: "https://example.com".into(),
            title: "old".into(),
            ..default()
        },
        VisitCount(1),
        LastVisitedAt(0),
        CreatedAt(0),
    ));

    app.world_mut().spawn(PageMetadata {
        url: "".into(),
        title: "new".into(),
        ..default()
    });

    app.update();

    let url_meta = app
        .world_mut()
        .query_filtered::<&PageMetadata, With<Url>>()
        .iter(app.world())
        .next()
        .unwrap();
    assert_eq!(url_meta.title, "old");
}
