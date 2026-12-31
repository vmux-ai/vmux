use crate::{OpenRequest, ZoomChange, ZoomRequest};
use bevy_app::prelude::*;
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::*;
use vmux_cef::prelude::RequestNavigate;
use vmux_contract::agent::AgentRequestDispatchPlugin;
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::space::{CurrentSpace, Space, SpaceId, SpaceProfile};
use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle, StackBundle};
use vmux_contract::layout::surface::{Browser, Current};
use vmux_contract::layout::tab::Tab;
use vmux_contract::page::{PaneFontZoomChange, PaneFontZoomRequest, PaneRestartRequest};
use vmux_contract::terminal::Terminal;
use vmux_ecs::host_spawn::{HostSpawnRoute, HostSpawnRouteKind};
use vmux_ecs::page::HostedPage;
use vmux_ecs::{LastActivatedAt, PageMetadata, PageOpenRequest, PageOpenTarget};
use vmux_manifest::command::CommandRuntimePlugin;

#[derive(Resource, Default)]
struct CapturedNavigateUrls(Vec<String>);

#[derive(Resource, Default)]
struct CapturedPageOpenRequests(Vec<PageOpenRequest>);

fn build_app() -> App {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_ecs::UiIpcPlugin,
        AgentRequestDispatchPlugin,
        vmux_manifest::RegistryPlugin,
        vmux_ecs::PrimitivesPlugin,
        CommandRuntimePlugin,
        crate::command::CommandPlugin,
    ))
    .add_message::<PageOpenRequest>()
    .add_systems(
        Update,
        capture_page_open_requests.after(vmux_ecs::DomainSet::Domain),
    )
    .init_resource::<CapturedNavigateUrls>()
    .init_resource::<CapturedPageOpenRequests>()
    .add_observer(
        |trigger: On<RequestNavigate>, mut captured: ResMut<CapturedNavigateUrls>| {
            captured.0.push(trigger.url.clone());
        },
    );
    app.world_mut().spawn(HostSpawnRoute {
        kind: HostSpawnRouteKind::Page,
        target: "vmux://terminal/",
    });
    app.world_mut().spawn(HostSpawnRoute {
        kind: HostSpawnRouteKind::Subtree,
        target: "vmux://sessions/",
    });
    for (url, title) in [
        ("vmux://services/", "Services"),
        ("vmux://settings/", "Settings"),
        ("vmux://team/", "Team"),
        ("vmux://spaces/", "Spaces"),
    ] {
        app.world_mut().spawn(HostedPage::subtree(url, title));
    }
    app.world_mut().spawn(HostSpawnRoute {
        kind: HostSpawnRouteKind::Scheme,
        target: "file",
    });
    app
}

fn capture_page_open_requests(
    mut reader: MessageReader<PageOpenRequest>,
    mut captured: ResMut<CapturedPageOpenRequests>,
) {
    captured.0.extend(reader.read().cloned());
}

fn build_focused_stack(app: &mut App) -> Entity {
    let space = app
        .world_mut()
        .spawn((
            Space,
            CurrentSpace,
            SpaceId("test".to_string()),
            SpaceProfile::default(),
            vmux_ecs::Active,
        ))
        .id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1), ChildOf(space)))
        .id();
    let pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(tab)))
        .id();
    let stack = app
        .world_mut()
        .spawn(StackBundle::default())
        .insert((ChildOf(pane), LastActivatedAt(1)))
        .id();
    app.world_mut().spawn(Browser).insert(ChildOf(stack));
    app.world_mut()
        .spawn(LocalActiveStackBundle::from(ActiveStack {
            tab: Some(tab),
            pane: Some(pane),
            stack: Some(stack),
        }));
    space
}

fn build_focused_terminal_stack(app: &mut App) -> Entity {
    let space = app
        .world_mut()
        .spawn((
            Space,
            CurrentSpace,
            SpaceId("test".to_string()),
            SpaceProfile::default(),
            vmux_ecs::Active,
        ))
        .id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1), ChildOf(space)))
        .id();
    let pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(tab)))
        .id();
    let stack = app
        .world_mut()
        .spawn(StackBundle::default())
        .insert((ChildOf(pane), LastActivatedAt(1)))
        .id();
    let view = app
        .world_mut()
        .spawn((Browser, Terminal))
        .insert(ChildOf(stack))
        .id();
    app.world_mut().entity_mut(stack).insert(Current {
        surface: Some(view),
        metadata: PageMetadata::default(),
    });
    app.world_mut()
        .spawn(LocalActiveStackBundle::from(ActiveStack {
            tab: Some(tab),
            pane: Some(pane),
            stack: Some(stack),
        }));
    space
}

fn build_focused_native_stack(app: &mut App, native_url: &str) -> Entity {
    let space = app
        .world_mut()
        .spawn((
            Space,
            CurrentSpace,
            SpaceId("test".to_string()),
            SpaceProfile::default(),
            vmux_ecs::Active,
        ))
        .id();
    let tab = app
        .world_mut()
        .spawn((Tab::default(), LastActivatedAt(1), ChildOf(space)))
        .id();
    let pane = app
        .world_mut()
        .spawn((Pane, LastActivatedAt(1), ChildOf(tab)))
        .id();
    let stack = app
        .world_mut()
        .spawn(StackBundle::default())
        .insert((ChildOf(pane), LastActivatedAt(1)))
        .id();
    let metadata = PageMetadata {
        url: native_url.to_string(),
        title: native_url.to_string(),
        icon: vmux_api::PageIcon::None,
        bg_color: None,
    };
    let view = app
        .world_mut()
        .spawn((Browser, metadata.clone()))
        .insert(ChildOf(stack))
        .id();
    app.world_mut().entity_mut(stack).insert(Current {
        surface: Some(view),
        metadata,
    });
    app.world_mut()
        .spawn(LocalActiveStackBundle::from(ActiveStack {
            tab: Some(tab),
            pane: Some(pane),
            stack: Some(stack),
        }));
    space
}

#[test]
fn in_place_with_explicit_url_routes_through_page_open() {
    let mut app = build_app();
    build_focused_stack(&mut app);

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest::from(Some("https://example.com".into())));

    app.update();

    let captured = app.world().resource::<CapturedNavigateUrls>();
    assert!(captured.0.is_empty());
    let page_opens = app.world().resource::<CapturedPageOpenRequests>();
    assert_eq!(page_opens.0.len(), 1);
    assert_eq!(page_opens.0[0].url, "https://example.com");
    assert!(matches!(page_opens.0[0].target, PageOpenTarget::Stack(_)));
}

#[test]
fn in_place_with_vmux_url_routes_through_page_open() {
    let mut app = build_app();
    build_focused_stack(&mut app);

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest::from(Some("vmux://sessions/vibe".into())));

    app.update();

    let navigates = app.world().resource::<CapturedNavigateUrls>();
    assert!(navigates.0.is_empty());
    let page_opens = app.world().resource::<CapturedPageOpenRequests>();
    assert_eq!(page_opens.0.len(), 1);
    assert_eq!(page_opens.0[0].url, "vmux://sessions/vibe");
    assert!(matches!(page_opens.0[0].target, PageOpenTarget::Stack(_)));
}

#[test]
fn in_place_from_plain_vmux_to_web_uses_page_open() {
    let mut app = build_app();
    build_focused_native_stack(&mut app, "vmux://history/");

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest::from(Some("https://mistral.ai".into())));

    app.update();

    let page_opens = app.world().resource::<CapturedPageOpenRequests>();
    assert_eq!(page_opens.0.len(), 1);
    assert_eq!(page_opens.0[0].url, "https://mistral.ai");
    let navigates = app.world().resource::<CapturedNavigateUrls>();
    assert!(navigates.0.is_empty());
}

#[test]
fn in_place_from_web_to_plain_vmux_uses_page_open() {
    let mut app = build_app();
    build_focused_native_stack(&mut app, "https://example.com/");

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest::from(Some("vmux://history/".into())));

    app.update();

    let page_opens = app.world().resource::<CapturedPageOpenRequests>();
    assert_eq!(page_opens.0.len(), 1);
    assert_eq!(page_opens.0[0].url, "vmux://history/");
    let navigates = app.world().resource::<CapturedNavigateUrls>();
    assert!(navigates.0.is_empty());
}

#[test]
fn in_place_to_settings_routes_through_page_open() {
    let mut app = build_app();
    build_focused_native_stack(&mut app, "https://example.com/");

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest::from(Some("vmux://settings/".into())));

    app.update();

    let navigates = app.world().resource::<CapturedNavigateUrls>();
    assert!(navigates.0.is_empty());
    let page_opens = app.world().resource::<CapturedPageOpenRequests>();
    assert_eq!(page_opens.0.len(), 1);
    assert_eq!(page_opens.0[0].url, "vmux://settings/");
    assert!(matches!(page_opens.0[0].target, PageOpenTarget::Stack(_)));
}

#[test]
fn in_place_to_terminal_routes_through_page_open() {
    let mut app = build_app();
    build_focused_native_stack(&mut app, "vmux://settings/");

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest::from(Some("vmux://terminal/".into())));

    app.update();

    let navigates = app.world().resource::<CapturedNavigateUrls>();
    assert!(navigates.0.is_empty());
    let page_opens = app.world().resource::<CapturedPageOpenRequests>();
    assert_eq!(page_opens.0.len(), 1);
    assert_eq!(page_opens.0[0].url, "vmux://terminal/");
    assert!(matches!(page_opens.0[0].target, PageOpenTarget::Stack(_)));
}

#[test]
fn in_place_to_file_routes_through_page_open() {
    let mut app = build_app();
    build_focused_native_stack(&mut app, "https://example.com/");

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest::from(Some("file:///tmp/x".into())));

    app.update();

    let navigates = app.world().resource::<CapturedNavigateUrls>();
    assert!(navigates.0.is_empty());
    let page_opens = app.world().resource::<CapturedPageOpenRequests>();
    assert_eq!(page_opens.0.len(), 1);
    assert_eq!(page_opens.0[0].url, "file:///tmp/x");
    assert!(matches!(page_opens.0[0].target, PageOpenTarget::Stack(_)));
}

#[test]
fn in_place_from_terminal_to_web_routes_through_page_open() {
    let mut app = build_app();
    build_focused_terminal_stack(&mut app);

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest::from(Some("https://google.com".into())));

    app.update();

    let navigates = app.world().resource::<CapturedNavigateUrls>();
    assert!(navigates.0.is_empty());
    let page_opens = app.world().resource::<CapturedPageOpenRequests>();
    assert_eq!(page_opens.0.len(), 1);
    assert_eq!(page_opens.0[0].url, "https://google.com");
    assert!(matches!(page_opens.0[0].target, PageOpenTarget::Stack(_)));
}

#[test]
fn zoom_in_on_terminal_emits_font_size_increase() {
    let mut app = build_app();
    build_focused_terminal_stack(&mut app);

    app.world_mut()
        .resource_mut::<Messages<ZoomRequest>>()
        .write(ZoomRequest::focused(ZoomChange::In));

    app.update();

    let cmds: Vec<PaneFontZoomRequest> = app
        .world_mut()
        .resource_mut::<Messages<PaneFontZoomRequest>>()
        .drain()
        .collect();
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].change, PaneFontZoomChange::Increase);
}

#[test]
fn zoom_reset_on_terminal_emits_font_size_reset() {
    let mut app = build_app();
    build_focused_terminal_stack(&mut app);

    app.world_mut()
        .resource_mut::<Messages<ZoomRequest>>()
        .write(ZoomRequest::focused(ZoomChange::Reset));

    app.update();

    let cmds: Vec<PaneFontZoomRequest> = app
        .world_mut()
        .resource_mut::<Messages<PaneFontZoomRequest>>()
        .drain()
        .collect();
    assert_eq!(cmds.len(), 1);
    assert_eq!(cmds[0].change, PaneFontZoomChange::Reset);
}

#[test]
fn reload_on_terminal_emits_pane_restart_request() {
    let mut app = build_app();
    build_focused_terminal_stack(&mut app);

    app.world_mut()
        .resource_mut::<Messages<crate::NavigationRequest>>()
        .write(crate::NavigationRequest::focused(
            crate::NavigationOperation::Reload,
        ));

    app.update();

    let restarts: Vec<PaneRestartRequest> = app
        .world_mut()
        .resource_mut::<Messages<PaneRestartRequest>>()
        .drain()
        .collect();
    assert_eq!(restarts.len(), 1);
}

#[test]
fn in_place_with_none_url_uses_startup_setting() {
    let mut app = build_app();
    let space = build_focused_stack(&mut app);
    app.world_mut()
        .entity_mut(space)
        .insert(vmux_contract::EffectiveStartupUrl(
            "https://startup.example".into(),
        ));

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest::from(None));

    app.update();

    let captured = app.world().resource::<CapturedNavigateUrls>();
    assert!(captured.0.is_empty());
    let page_opens = app.world().resource::<CapturedPageOpenRequests>();
    assert_eq!(page_opens.0.len(), 1);
    assert_eq!(page_opens.0[0].url, "https://startup.example");
}

#[test]
fn in_place_with_none_url_and_no_startup_does_not_navigate() {
    let mut app = build_app();
    build_focused_stack(&mut app);

    app.world_mut()
        .resource_mut::<Messages<OpenRequest>>()
        .write(OpenRequest::from(None));

    app.update();

    let captured = app.world().resource::<CapturedNavigateUrls>();
    assert!(captured.0.is_empty());
    let page_opens = app.world().resource::<CapturedPageOpenRequests>();
    assert!(page_opens.0.is_empty());
}
