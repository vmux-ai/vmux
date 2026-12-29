use super::*;
use bevy_math::prelude::*;
#[cfg(target_os = "macos")]
use bevy_window::prelude::*;
use vmux_api::browser::AgentOpenBrowser;
use vmux_api::open_target::PaneDirection;
use vmux_cef::prelude::Browsers;
#[cfg(target_os = "macos")]
use vmux_cef::prelude::HostWindow;
use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle, StackBundle};
#[cfg(target_os = "macos")]
use vmux_contract::layout::surface::LayoutCef;
#[cfg(target_os = "macos")]
use vmux_contract::layout::window::WindowHost;
use vmux_ecs::LastActivatedAt;
#[cfg(target_os = "macos")]
use vmux_ecs::UiEvent;
use vmux_ecs::{PageOpenRequest, PageOpenTarget};
use vmux_flex::prelude::ComputedNode;

#[cfg(target_os = "macos")]
struct ModalFixture {
    app: App,
    window: Entity,
    owner: Entity,
    stack: Entity,
    session: Entity,
    view: Entity,
    request_id: String,
}

#[cfg(target_os = "macos")]
impl ModalFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::PrimitivesPlugin,
            vmux_ecs::UiIpcPlugin,
            vmux_contract::agent::AgentRequestDispatchPlugin,
            BrowserOpenPlugin,
        ))
        .insert_non_send(Browsers::default());
        let window = app.world_mut().spawn(Window::default()).id();
        let owner = app
            .world_mut()
            .spawn((
                LayoutCef,
                HostWindow(window),
                WindowHost(window),
                vmux_ecs::PageMetadata {
                    url: "vmux://layout/".into(),
                    ..Default::default()
                },
            ))
            .id();
        let pane = app.world_mut().spawn(ComputedNode::default()).id();
        let session = app
            .world_mut()
            .spawn(vmux_api::session::SessionId("source".into()))
            .id();
        let stack = app
            .world_mut()
            .spawn((
                StackBundle::default(),
                ChildOf(pane),
                vmux_contract::browser::BrowserSource {
                    entity: session,
                    id: "source".into(),
                    auth_pending: true,
                },
            ))
            .insert(vmux_ecs::PageMetadata {
                url: "vmux://start/onboarding/agent".into(),
                ..Default::default()
            })
            .id();
        let view = app
            .world_mut()
            .spawn((
                vmux_contract::browser::BrowserAuthTarget { source: session },
                ChildOf(stack),
                HostWindow(window),
                WindowHost(window),
                vmux_ecs::PageMetadata {
                    url: "vmux://start/onboarding/agent".into(),
                    title: "Setup Mistral Vibe".into(),
                    icon: vmux_api::PageIcon::from("https://example.test/favicon.svg"),
                    ..Default::default()
                },
            ))
            .id();
        Self {
            app,
            window,
            owner,
            stack,
            session,
            view,
            request_id: String::new(),
        }
    }

    fn request(&mut self, url: &str) {
        let request_id = AgentRequestId::new();
        self.request_id = request_id.to_string();
        self.app.world_mut().write_message(AgentRequestMessage {
            reply: AgentReply::new(request_id),
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: None,
            },
            payload: AgentOpenBrowser {
                url: url.into(),
                source: Some("source".into()),
            },
        });
    }

    fn open(&mut self, url: &str) -> Entity {
        self.request(url);
        self.app.update();
        self.app.update();
        self.app
            .world_mut()
            .query_filtered::<Entity, With<crate::PopupWebview>>()
            .single(self.app.world())
            .unwrap()
    }
}

#[test]
#[cfg(target_os = "macos")]
fn a_replaced_launch_cannot_open_a_popup_for_the_same_setup_session() {
    let mut fixture = ModalFixture::new();
    let old = vmux_api::ProcessId::default();
    let current = vmux_api::ProcessId::default();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.session)
        .insert(vmux_ecs::ProcessAnchor(current));
    for (anchor, allowed) in [(old, false), (current, true)] {
        fixture.app.world_mut().write_message(AgentRequestMessage {
            reply: AgentReply::new(AgentRequestId::new()),
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: Some(anchor),
            },
            payload: AgentOpenBrowser {
                source: Some("source".into()),
                url: "https://example.test/auth".into(),
            },
        });
        fixture.app.update();
        fixture.app.update();
        assert_eq!(
            fixture
                .app
                .world_mut()
                .query_filtered::<Entity, With<crate::PopupWebview>>()
                .iter(fixture.app.world())
                .count(),
            usize::from(allowed)
        );
        assert!(
            fixture
                .app
                .world()
                .resource::<Messages<PageOpenRequest>>()
                .is_empty()
        );
    }
}

#[test]
#[cfg(target_os = "macos")]
fn authentication_keyboard_ownership_tracks_its_window_and_preserves_the_popup() {
    let mut fixture = ModalFixture::new();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.window)
        .insert(vmux_ecs::Active);
    let popup = fixture.open("https://example.test/auth");
    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.owner,
        payload: vmux_api::browser::BrowserModalBoundsRequest {
            id: fixture.request_id.clone(),
            left: 10.0,
            top: 20.0,
            width: 360.0,
            height: 560.0,
        },
    });
    fixture.app.world_mut().flush();
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::KeyboardOwner>(popup)
            .is_some()
    );
    let other = fixture
        .app
        .world_mut()
        .spawn((Window::default(), vmux_ecs::Active))
        .id();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.window)
        .remove::<vmux_ecs::Active>();
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::KeyboardOwner>(popup)
            .is_none()
    );
    assert!(fixture.app.world().get_entity(popup).is_ok());
    fixture
        .app
        .world_mut()
        .entity_mut(other)
        .remove::<vmux_ecs::Active>();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.window)
        .insert(vmux_ecs::Active);
    fixture.app.update();
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::KeyboardOwner>(popup)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .get::<crate::InfrastructureWebview>(popup)
            .is_some()
    );
}

#[test]
#[cfg(target_os = "macos")]
fn sign_in_requests_in_one_frame_keep_only_the_latest_modal() {
    let mut fixture = ModalFixture::new();
    fixture.request("https://example.test/auth?attempt=1");
    let url = "https://example.test/auth?attempt=2";
    fixture.request(url);
    fixture.app.update();
    fixture.app.update();
    let popup = fixture
        .app
        .world_mut()
        .query_filtered::<Entity, With<crate::PopupWebview>>()
        .single(fixture.app.world())
        .unwrap();
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::PageMetadata>(popup)
            .unwrap()
            .url,
        url
    );
}

#[test]
#[cfg(target_os = "macos")]
fn setup_sign_in_opens_a_source_window_modal_without_replacing_the_conversation() {
    let mut fixture = ModalFixture::new();
    let url = "https://example.test/auth?state=%2B%2F&challenge=a+b";
    let popup = fixture.open(url);
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::PageMetadata>(popup)
            .unwrap()
            .url,
        url
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_cef::prelude::HostWindow>(popup)
            .unwrap()
            .0,
        fixture.window
    );
    assert_eq!(
        fixture.app.world().get::<ChildOf>(popup).unwrap().parent(),
        fixture.owner
    );
    assert_eq!(
        fixture
            .app
            .world()
            .get::<vmux_ecs::PageMetadata>(fixture.stack)
            .unwrap()
            .url,
        "vmux://start/onboarding/agent"
    );
    assert!(
        fixture
            .app
            .world()
            .get::<vmux_contract::FixedWindowOverlay>(popup)
            .is_some()
    );
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<PageOpenRequest>>()
            .is_empty()
    );
    assert!(
        fixture
            .app
            .world()
            .resource::<Messages<OpenBesideRequest>>()
            .is_empty()
    );
}

#[test]
#[cfg(target_os = "macos")]
fn setup_sign_in_stays_open_while_target_active_and_closes_when_dismissed_or_cleared() {
    #[derive(Resource, Default)]
    struct Dismissed(Vec<Entity>);

    fn record_dismissed(
        trigger: On<vmux_contract::browser::BrowserAuthDismissed>,
        mut dismissed: ResMut<Dismissed>,
    ) {
        dismissed.0.push(trigger.event().view);
    }

    let mut fixture = ModalFixture::new();
    fixture
        .app
        .init_resource::<Dismissed>()
        .add_observer(record_dismissed);
    let popup = fixture.open("https://example.test/auth");
    fixture.app.update();
    assert!(fixture.app.world().get_entity(popup).is_ok());

    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.owner,
        payload: vmux_api::browser::BrowserModalCloseRequest {
            id: fixture.request_id.clone(),
        },
    });
    fixture.app.world_mut().flush();
    assert!(fixture.app.world().get_entity(popup).is_err());
    assert_eq!(
        fixture.app.world().resource::<Dismissed>().0,
        vec![fixture.view]
    );

    let popup = fixture.open("https://example.test/auth?retry=1");
    fixture.app.update();
    assert!(fixture.app.world().get_entity(popup).is_ok());
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.view)
        .remove::<vmux_contract::browser::BrowserAuthTarget>();
    fixture.app.update();
    assert!(fixture.app.world().get_entity(popup).is_err());
}

#[test]
#[cfg(target_os = "macos")]
fn modal_bounds_and_close_intents_are_scoped_to_the_current_window_and_request() {
    let mut fixture = ModalFixture::new();
    let old = fixture.open("https://example.test/auth?attempt=1");
    let id = fixture.request_id.clone();
    let popup = fixture.open("https://example.test/auth?attempt=2");
    assert!(fixture.app.world().get_entity(old).is_err());
    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.owner,
        payload: vmux_api::browser::BrowserModalCloseRequest { id },
    });
    fixture.app.world_mut().flush();
    assert!(fixture.app.world().get_entity(popup).is_ok());
    let current = fixture.request_id.clone();
    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.view,
        payload: vmux_api::browser::BrowserModalBoundsRequest {
            id: current.clone(),
            left: 10.0,
            top: 20.0,
            width: 500.0,
            height: 600.0,
        },
    });
    fixture.app.world_mut().flush();
    assert!(
        fixture
            .app
            .world()
            .get::<crate::PopupBounds>(popup)
            .is_none()
    );
    fixture.app.world_mut().trigger(UiEvent {
        page: fixture.owner,
        payload: vmux_api::browser::BrowserModalBoundsRequest {
            id: current.clone(),
            left: 10.0,
            top: 20.0,
            width: 500.0,
            height: 600.0,
        },
    });
    fixture.app.world_mut().flush();
    assert!(
        fixture
            .app
            .world()
            .get::<crate::PopupBounds>(popup)
            .is_some()
    );
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.view)
        .remove::<vmux_contract::browser::BrowserAuthTarget>();
    fixture.app.update();
    assert!(fixture.app.world().get_entity(popup).is_err());
}

#[test]
fn account_pages_preserve_the_source_and_choose_layout_from_logical_width() {
    for (physical_width, inverse_scale, wide) in [
        (2400.0, 0.5, true),
        (1200.0, 0.5, false),
        (600.0, 1.0, false),
    ] {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            vmux_ecs::time::TimePlugin,
            vmux_ecs::PrimitivesPlugin,
            vmux_ecs::UiIpcPlugin,
            vmux_contract::agent::AgentRequestDispatchPlugin,
        ))
        .add_plugins(BrowserOpenPlugin)
        .insert_non_send(Browsers::default())
        .add_message::<AgentRequestMessage<AgentOpenBrowser>>()
        .add_message::<AgentCommandResponse>()
        .add_message::<OpenBesideRequest>()
        .add_message::<PageOpenRequest>();
        let pane = app
            .world_mut()
            .spawn(ComputedNode {
                size: Vec2::new(physical_width, 900.0),
                inverse_scale_factor: inverse_scale,
                ..Default::default()
            })
            .id();
        let source = "sign-in/source?draft#1";
        let source_url = "vmux://start/onboarding/agent";
        let session = app
            .world_mut()
            .spawn(vmux_api::session::SessionId(source.into()))
            .id();
        let stack = app
            .world_mut()
            .spawn((StackBundle::default(), ChildOf(pane)))
            .id();
        app.world_mut().entity_mut(stack).insert((
            vmux_contract::browser::BrowserSource {
                entity: session,
                id: source.into(),
                auth_pending: !cfg!(target_os = "macos"),
            },
            vmux_ecs::PageMetadata {
                url: source_url.into(),
                ..Default::default()
            },
        ));
        let other_pane = app.world_mut().spawn_empty().id();
        let other_stack = app
            .world_mut()
            .spawn((StackBundle::default(), ChildOf(other_pane)))
            .id();
        app.world_mut()
            .spawn(LocalActiveStackBundle::from(ActiveStack {
                pane: Some(other_pane),
                stack: Some(other_stack),
                ..Default::default()
            }));
        let url = "https://example.test/auth?state=%2B%2F&challenge=a+b";
        app.world_mut().write_message(AgentRequestMessage {
            reply: AgentReply::new(AgentRequestId::new()),
            origin: CommandOrigin::Agent {
                sid: None,
                anchor: None,
            },
            payload: AgentOpenBrowser {
                url: url.into(),
                source: Some(source.into()),
            },
        });
        app.update();
        assert_eq!(
            app.world()
                .get::<vmux_ecs::PageMetadata>(stack)
                .unwrap()
                .url,
            source_url
        );
        let beside = app
            .world_mut()
            .resource_mut::<Messages<OpenBesideRequest>>()
            .drain()
            .collect::<Vec<_>>();
        let pages = app
            .world_mut()
            .resource_mut::<Messages<PageOpenRequest>>()
            .drain()
            .collect::<Vec<_>>();
        if wide {
            assert_eq!(beside.len(), 1);
            assert_eq!(beside[0].pane, pane);
            assert_eq!(beside[0].direction, Some(PaneDirection::Right));
            assert_eq!(beside[0].url, url);
            assert!(pages.is_empty());
        } else {
            assert!(beside.is_empty());
            assert_eq!(pages.len(), 1);
            assert_eq!(pages[0].url, url);
            let PageOpenTarget::Stack(opened) = pages[0].target else {
                panic!("a narrow pane must open a new Stack");
            };
            assert_ne!(opened, stack);
            assert_eq!(app.world().get::<ChildOf>(opened).unwrap().parent(), pane);
            assert!(app.world().get::<LastActivatedAt>(pane).is_some());
        }
    }
}
