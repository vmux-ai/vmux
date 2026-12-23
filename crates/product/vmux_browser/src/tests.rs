use super::*;
use crate::host::*;
use vmux_ecs::overlay::WindowOverlay;
use vmux_ecs::{
    PageIdentity, PageMetadata, PageOpenHandled, PageOpenRequest, PageOpenSet, PageOpenTarget,
    PageOpenTask,
};
use vmux_flex::prelude::{ComputedNode, Node, UiRect, Val};
use vmux_layout::settings::LayoutSettings;
use vmux_layout::stack::Stack;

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

#[cfg(target_os = "macos")]
#[test]
fn a_handoff_waits_for_the_frame_from_its_new_navigation() {
    let mut app = App::new();
    app.init_resource::<crate::page_lifecycle::OpenPageDropdown>()
        .add_plugins((
            crate::native_history::NativeHistoryPlugin,
            crate::page_lifecycle::PageLifecyclePlugin,
        ));
    let mailbox = vmux_webview::mailbox::PageLifecycleMailbox::default();
    app.world_mut()
        .spawn(vmux_webview::mailbox::PageLifecycleReceiver(mailbox));

    let navigation = vmux_ecs::PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn(vmux_ecs::PageNavigation::new(navigation))
        .id();
    let mut handoff = vmux_layout::hosted_page::SurfaceHandoff::new(
        Vec::new(),
        navigation,
        1,
        std::time::Duration::ZERO,
    );
    handoff.navigation_started = true;
    let page = app
        .world_mut()
        .spawn((
            HostedPageLifecycle {
                navigation_revision: 2,
                frame_revision_applied: 1,
                frames_applied: 2,
                hydration_frame_count: Some(2),
                ..Default::default()
            },
            handoff,
            ChildOf(stack),
        ))
        .id();

    app.update();
    assert!(
        app.world()
            .get::<vmux_layout::hosted_page::SurfacePaintReady>(page)
            .is_none()
    );

    app.world_mut()
        .get_mut::<HostedPageLifecycle>(page)
        .unwrap()
        .frame_revision_applied = 2;
    app.update();
    assert!(
        app.world()
            .get::<vmux_layout::hosted_page::SurfacePaintReady>(page)
            .is_none()
    );

    app.world_mut()
        .get_mut::<HostedPageLifecycle>(page)
        .unwrap()
        .frame_revision_painted = 2;
    app.update();
    assert!(
        app.world()
            .get::<vmux_layout::hosted_page::SurfacePaintReady>(page)
            .is_some()
    );

    app.world_mut()
        .entity_mut(page)
        .remove::<vmux_layout::hosted_page::SurfacePaintReady>();
    app.world_mut()
        .get_mut::<vmux_layout::hosted_page::SurfaceHandoff>(page)
        .unwrap()
        .baseline_navigation_revision = 2;
    app.update();
    assert!(
        app.world()
            .get::<vmux_layout::hosted_page::SurfacePaintReady>(page)
            .is_none()
    );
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
    let handle = |url: &str, responser: bevy_cef::core::prelude::Responser| {
        scheme_proxy::favicon::FaviconProxyEnvelope::handle_cef(url, responser.clone(), &favicon)
            || scheme_proxy::map_tile::MapTileProxyEnvelope::handle_cef(url, responser, &map_tile)
    };
    let (tx, rx) = async_channel::bounded(1);
    assert!(handle(
        "vmux://favicon/host/127.0.0.1.png",
        bevy_cef::core::prelude::Responser(tx),
    ));
    let response = rx.try_recv().expect("rejected favicon should respond 400");
    assert_eq!(response.status_code, 400);

    let (tx, rx) = async_channel::bounded(1);
    assert!(handle(
        "vmux://map/tiles/light/19/0/0.png",
        bevy_cef::core::prelude::Responser(tx),
    ));
    let response = rx.try_recv().expect("rejected map tile should respond 400");
    assert_eq!(response.status_code, 400);

    let (tx, rx) = async_channel::bounded(1);
    assert!(!handle(
        "vmux://history/",
        bevy_cef::core::prelude::Responser(tx),
    ));
    assert!(rx.try_recv().is_err());
}

#[test]
fn pending_navigation_updates_keep_only_the_latest_request() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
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
        MinimalPlugins,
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
    assert!(
        CefStartup::command_line()
            .switch_values
            .contains(&("disable-features", "BackForwardCache"))
    );
}

#[test]
fn reported_title_wins_unless_it_is_absent_or_blank() {
    let meta = PageMetadata {
        title: "host".to_string(),
        ..Default::default()
    };
    assert_eq!(crate::state::PagePresentation::title(&meta, None), "host");
    assert_eq!(
        crate::state::PagePresentation::title(&meta, Some(&PageIdentity::from("reported"))),
        "reported"
    );
    assert_eq!(
        crate::state::PagePresentation::title(&meta, Some(&PageIdentity::from(""))),
        "host",
        "a page that blanks its own title has nothing to say, so the host name stands"
    );
    assert_eq!(
        crate::state::PagePresentation::title(&meta, Some(&PageIdentity::default())),
        "host",
        "an identity reporting only an icon must not blank the title"
    );
}

#[test]
fn agent_cli_url_redirects_tab_to_session_id() {
    let mut app = App::new();
    let (_, receiver) = async_channel::unbounded();
    app.add_plugins((
        MinimalPlugins,
        vmux_ecs::time::TimePlugin,
        vmux_command::CommandRuntimePlugin,
        vmux_layout::LayoutContractPlugin,
        crate::page::PagePlugin,
        crate::navigation::NavigationPlugin,
    ))
    .insert_resource(bevy_cef::prelude::WebviewCommittedNavigationReceiver(
        receiver,
    ));

    let stack = app
        .world_mut()
        .spawn((
            Stack::default(),
            PageMetadata {
                url: "vmux://sessions/vibe/".to_string(),
                ..default()
            },
        ))
        .id();
    let child = app
        .world_mut()
        .spawn((
            Browser,
            PageMetadata {
                url: "vmux://sessions/vibe/".to_string(),
                ..default()
            },
            ChildOf(stack),
        ))
        .id();
    app.world_mut()
        .entity_mut(stack)
        .insert(vmux_layout::page_slot::Current::new(
            Some(child),
            PageMetadata {
                url: "vmux://sessions/vibe/".to_string(),
                ..default()
            },
        ));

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

#[test]
fn layout_fixed_offsets_use_computed_header_rect() {
    let computed = ComputedNode {
        size: Vec2::new(1_544.0, 168.0),
        center: Vec2::new(788.0, 84.0),
        inverse_scale_factor: 0.5,
        ..default()
    };
    let offsets = LayoutFixedOffsets::from_node(&computed, 1_600.0).expect("offsets");

    assert_eq!(offsets.left, 8.0);
    assert_eq!(offsets.top, 0.0);
    assert_eq!(offsets.right, 20.0);
    assert_eq!(offsets.height, 84.0);
}

pub(crate) fn test_layout_settings_with_radius(radius: f32) -> LayoutSettings {
    LayoutSettings {
        radius,
        window: vmux_layout::settings::WindowSettings { padding: 0.0 },
        pane: vmux_layout::settings::PaneSettings::default(),
        side_sheet: vmux_layout::settings::SideSheetSettings::default(),
        focus_ring: vmux_layout::settings::FocusRingSettings::default(),
    }
}

#[test]
fn appearance_change_updates_cef_color_scheme() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .insert_resource(test_layout_settings_with_radius(0.0))
        .init_resource::<vmux_ecs::AppearanceState>()
        .init_resource::<CefColorScheme>()
        .add_message::<bevy_cef::core::prelude::WebviewCommittedNavigationEvent>()
        .add_plugins(crate::appearance::AppearancePlugin);
    app.update();
    app.world_mut()
        .resource_mut::<vmux_ecs::AppearanceState>()
        .mode = vmux_ecs::ColorScheme::Light;
    app.update();
    assert_eq!(
        app.world().resource::<CefColorScheme>().0,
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
        .spawn((Browser, WebviewSource::new("https://example.com")))
        .id();
    let modal = app
        .world_mut()
        .spawn((
            Browser,
            WindowOverlay,
            WebviewSource::new("vmux://command-bar/"),
        ))
        .id();

    app.update();

    for entity in [page, modal] {
        assert!(app.world().get::<WebviewWindowed>(entity).is_some());
        assert!(app.world().get::<WebviewNativeOverlay>(entity).is_none());
    }
}

#[test]
fn layout_state_padding_reads_effective_window_node_padding() {
    let node = Node {
        padding: UiRect {
            top: Val::Px(10.0),
            right: Val::Px(11.0),
            bottom: Val::Px(12.0),
            left: Val::Px(13.0),
        },
        ..default()
    };

    assert_eq!(
        LayoutWindowPadding::from_node(&node),
        LayoutWindowPadding {
            top: 10.0,
            right: 11.0,
            bottom: 12.0,
            left: 13.0,
        }
    );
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

        let routes = BrowserPlugin::scheme_routes("vmux", &manifests);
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
        let config = CefEmbeddedPageConfig::default().with_bridge_origins(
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
