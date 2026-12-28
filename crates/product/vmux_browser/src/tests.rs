use super::*;
use crate::host::*;
use vmux_cef::core::prelude::{Responser, WebviewCommittedNavigationEvent};
use vmux_cef::prelude::WebviewCommittedNavigationReceiver;
use vmux_contract::layout::LayoutContractPlugin;
use vmux_contract::layout::stack::Stack;
use vmux_contract::layout::surface::Current;
use vmux_contract::layout::{
    FocusRingSettings, LayoutSettings, PaneSettings, SideSheetSettings, WindowSettings,
};
use vmux_contract::overlay::WindowOverlay;
use vmux_contract::{PageOpenHandled, PageOpenTask};
use vmux_ecs::{PageMetadata, PageOpenRequest, PageOpenSet, PageOpenTarget};
use vmux_feature::command::CommandRuntimePlugin;
use vmux_flex::prelude::ComputedNode;

#[cfg(test)]
#[derive(Resource, Default)]
struct SeenPageOpens(Vec<String>);

#[cfg(test)]
fn record_page_opens(
    tasks: Query<(Entity, &PageOpenTask), Without<PageOpenHandled>>,
    mut seen: ResMut<SeenPageOpens>,
    mut commands: Commands,
) {
    for (entity, task) in &tasks {
        seen.0.push(task.url.clone());
        commands.entity(entity).insert(PageOpenHandled);
    }
}

#[test]
fn custom_scheme_proxy_rejects_invalid_favicon_and_map_requests_and_passes_through_pages() {
    let mut app = App::new();
    app.add_plugins((
        scheme_proxy::favicon::FaviconProxyPlugin,
        scheme_proxy::map_tile::MapTileProxyPlugin,
    ));
    let favicon = app
        .world()
        .resource::<scheme_proxy::favicon::FaviconProxySender>()
        .clone();
    let map_tile = app
        .world()
        .resource::<scheme_proxy::map_tile::MapTileProxySender>()
        .clone();
    let handle = |url: &str, responser: Responser| {
        scheme_proxy::favicon::FaviconProxyEnvelope::handle_cef(url, responser.clone(), &favicon)
            || scheme_proxy::map_tile::MapTileProxyEnvelope::handle_cef(url, responser, &map_tile)
    };
    let (tx, rx) = vmux_channel::ChannelSender::bounded(1);
    assert!(handle(
        "vmux://favicon/host/127.0.0.1.png",
        vmux_cef::core::prelude::Responser(tx),
    ));
    let response = rx.try_recv().expect("rejected favicon should respond 400");
    assert_eq!(response.status_code, 400);

    let (tx, rx) = vmux_channel::ChannelSender::bounded(1);
    assert!(handle(
        "vmux://map/tiles/light/19/0/0.png",
        vmux_cef::core::prelude::Responser(tx),
    ));
    let response = rx.try_recv().expect("rejected map tile should respond 400");
    assert_eq!(response.status_code, 400);

    let (tx, rx) = vmux_channel::ChannelSender::bounded(1);
    assert!(!handle(
        "vmux://history/",
        vmux_cef::core::prelude::Responser(tx),
    ));
    assert!(rx.try_recv().is_none());
}

#[test]
fn pending_navigation_updates_keep_only_the_latest_request() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_ecs::time::TimePlugin,
        crate::page::PagePlugin,
    ));
    let webview = app.world_mut().spawn_empty().id();
    app.world_mut()
        .resource_mut::<Messages<PendingNavigationUpdate>>()
        .write(PendingNavigationUpdate::set(
            webview,
            [1; 16],
            std::time::Duration::ZERO,
            None,
        ));
    app.world_mut()
        .resource_mut::<Messages<PendingNavigationUpdate>>()
        .write(PendingNavigationUpdate::set(
            webview,
            [2; 16],
            std::time::Duration::ZERO,
            None,
        ));

    app.update();

    let world = app.world_mut();
    let mut pending = world.query::<&PendingNavigationSnapshot>();
    let pending = pending.iter(world).collect::<Vec<_>>();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].request_id, [2; 16]);
}

#[test]
fn page_open_keeps_only_the_latest_request_for_a_stack() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_ecs::time::TimePlugin,
        crate::page::PagePlugin,
    ))
    .init_resource::<SeenPageOpens>()
    .add_systems(
        Update,
        record_page_opens.in_set(PageOpenSet::HandleKnownPages),
    );
    let stack = app.world_mut().spawn(Stack::default()).id();
    for (url, request_id) in [
        ("vmux://sessions/", Some([1; 16])),
        ("vmux://projects/", None),
    ] {
        app.world_mut().write_message(PageOpenRequest {
            target: PageOpenTarget::Stack(stack),
            url: url.to_string(),
            request_id,
        });
    }

    app.update();

    assert_eq!(
        app.world().resource::<SeenPageOpens>().0,
        ["vmux://projects/"]
    );
    let world = app.world_mut();
    let mut awaiting = world.query::<&PageOpenAwaitSnapshot>();
    assert_eq!(awaiting.iter(world).count(), 0);
}

#[test]
fn cef_disables_bfcache_for_extension_ports() {
    assert!(BrowserPlugin::CEF_SWITCH_VALUES.contains(&("disable-features", "BackForwardCache")));
}

#[test]
fn page_cef_uses_opaque_dark_initial_background() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    let page = app
        .world_mut()
        .spawn(BrowserBundle::from("https://example.com"))
        .id();

    assert!(
        app.world()
            .get::<WebviewOpaqueWindowedBackground>(page)
            .is_some()
    );
}

#[test]
fn page_cef_allows_native_first_responder() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    let page = app
        .world_mut()
        .spawn(BrowserBundle::from("https://example.com"))
        .id();

    assert!(
        app.world()
            .get::<WebviewWindowedNativeFocus>(page)
            .is_some(),
        "windowed web pages must allow native first-responder so they are typeable without a click"
    );
}

#[test]
fn agent_cli_url_redirects_tab_to_session_id() {
    let mut app = App::new();
    let (_, receiver) = vmux_channel::ChannelSender::unbounded();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_ecs::time::TimePlugin,
        CommandRuntimePlugin,
        LayoutContractPlugin,
        crate::page::PagePlugin,
        crate::navigation::NavigationPlugin,
    ))
    .insert_resource(WebviewCommittedNavigationReceiver(receiver.0));

    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: "vmux://sessions/vibe/".to_string(),
                ..Default::default()
            },
        ))
        .id();
    let child = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://sessions/vibe/".to_string(),
                ..Default::default()
            },
            ChildOf(stack),
        ))
        .id();
    app.world_mut().entity_mut(stack).insert(Current {
        surface: Some(child),
        metadata: PageMetadata {
            url: "vmux://sessions/vibe/".to_string(),
            ..Default::default()
        },
    });

    app.update();

    app.world_mut().get_mut::<PageMetadata>(child).unwrap().url =
        "vmux://sessions/vibe/abc-123".to_string();

    app.update();

    let stack_url = app.world().get::<PageMetadata>(stack).unwrap().url.clone();
    assert_eq!(stack_url, "vmux://sessions/vibe/abc-123");
}

#[test]
fn a_pointer_hits_only_interactive_regions() {
    let rect = ComputedNode::from_origin(Vec2::new(100.0, 40.0));

    assert!(
        CefPointerHitRect {
            rect,
            interactive: true
        }
        .contains(Vec2::new(100.0, 40.0))
    );
    assert!(
        !CefPointerHitRect {
            rect,
            interactive: true
        }
        .contains(Vec2::new(100.1, 20.0))
    );
    assert!(
        !CefPointerHitRect {
            rect,
            interactive: false
        }
        .contains(Vec2::new(50.0, 20.0))
    );
}

pub(crate) fn test_layout_settings_with_radius(radius: f32) -> LayoutSettings {
    LayoutSettings {
        radius,
        window: WindowSettings { padding: 0.0 },
        pane: PaneSettings::default(),
        side_sheet: SideSheetSettings::default(),
        focus_ring: FocusRingSettings::default(),
    }
}

#[test]
fn appearance_change_updates_cef_color_scheme() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<WebviewCommittedNavigationEvent>()
        .add_plugins(crate::appearance::AppearancePlugin);
    let scheme_entity = app.world_mut().spawn(CefColorScheme::default()).id();
    app.world_mut().spawn(test_layout_settings_with_radius(0.0));
    app.update();
    app.world_mut()
        .query::<&mut vmux_contract::AppearanceState>()
        .single_mut(app.world_mut())
        .unwrap()
        .mode = vmux_contract::ColorScheme::Light;
    app.update();
    assert_eq!(
        app.world().get::<CefColorScheme>(scheme_entity).unwrap().0,
        CefColorMode::Light
    );
}

#[test]
fn every_cef_browser_is_windowed_with_no_overlay_markers() {
    let mut app = App::new();
    app.world_mut().insert_non_send(Browsers::default());
    app.add_plugins(BrowserSchedulePlugin);
    let page = app
        .world_mut()
        .spawn((Browser, WebviewSource::from("https://example.com")))
        .id();
    let modal = app
        .world_mut()
        .spawn((
            Browser,
            WindowOverlay,
            WebviewSource::from("vmux://command-bar/"),
        ))
        .id();

    app.update();

    for entity in [page, modal] {
        assert!(app.world().get::<WebviewWindowed>(entity).is_some());
        assert!(app.world().get::<WebviewNativeOverlay>(entity).is_none());
    }
}

mod browser_navigate_flow;
mod open_in_place_flow;

mod embedded_route_registration {
    use super::*;
    use vmux_ecs::page::{PageManifest, PagePlacement};

    #[test]
    fn non_embedded_page_manifests_derive_canonical_scheme_routes() {
        let manifests = [
            PageManifest {
                route: "file://",
                url: "file://",
                asset_host: "files",
                owns_subtree: true,
                title: "Files",
                title_message_id: None,
                replaces_command: None,
                keywords: &[],
                icon: None,
                command_bar: false,
                startup: false,
                reports_title: false,
                placement: PagePlacement::DEFAULT,
            },
            PageManifest {
                route: "git://",
                url: "git://",
                asset_host: "git",
                owns_subtree: true,
                title: "Git",
                title_message_id: None,
                replaces_command: None,
                keywords: &[],
                icon: None,
                command_bar: false,
                startup: false,
                reports_title: false,
                placement: PagePlacement::DEFAULT,
            },
            PageManifest {
                route: "vmux://history/",
                url: "vmux://history/",
                asset_host: "history",
                owns_subtree: true,
                title: "History",
                title_message_id: None,
                replaces_command: None,
                keywords: &[],
                icon: None,
                command_bar: false,
                startup: false,
                reports_title: false,
                placement: PagePlacement::DEFAULT,
            },
        ];

        let routes = Vec::from(EmbeddedSchemeRoutes("vmux", &manifests));
        assert_eq!(routes.len(), 2);
        assert_eq!(routes[0].scheme, "file");
        assert_eq!(routes[0].host, "files");
        assert!(routes[0].trusted_ipc);
        assert!(routes[0].extension_free);
        assert!(routes[0].register_handler);
        assert!(!routes[0].strip_self_host);

        assert_eq!(routes[1].scheme, "git");
        assert_eq!(routes[1].host, "git");
        assert!(!routes[1].trusted_ipc);
        assert!(!routes[1].extension_free);
        assert!(!routes[1].register_handler);
        assert!(routes[1].strip_self_host);
    }

    #[test]
    fn builtin_bridge_origins_allow_vmux_ai_https_only() {
        let config = CefEmbeddedPageEnvConfig::default().with_bridge_origins(
            BridgeOrigin::BUILTIN
                .iter()
                .map(|origin| (*origin).to_string())
                .collect(),
        );
        assert!(config.is_bridge_allowed_origin("https://vmux.ai/use-cases"));
        assert!(!config.is_bridge_allowed_origin("http://vmux.ai/use-cases"));
        assert!(!config.is_bridge_allowed_origin("https://evil.example/use-cases"));
    }
}
