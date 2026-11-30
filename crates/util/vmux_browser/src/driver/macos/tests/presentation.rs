use super::super::embedder::{PageOutbox, PageWaker};
use super::super::mailbox::{
    PageMetadataMailbox, PageMetadataReceiver, PageMetadataSender, PageMetadataUpdate,
};
use super::super::presentation::{Placement, PresentationCompleted, SurfacePresentationPlugin};
use super::super::renderer::PageRenderer;
use super::super::simulator_frame::{SimulatorFrame, SimulatorFrameRequest};
use super::super::surface_state::{
    AppliedSurfacePresentation, CachedNativeFrame, SURFACE_SETTLE_TIMEOUT, SurfaceHistory,
    SurfacePresentation, SurfaceSettleWake,
};
use super::super::{MacosBrowserPlugin, apply_metadata, sync_surface_interaction};
use crate::driver::native_focus::{HostedSurface, HostedSurfaceGeneration};
use crate::present::PaneFrame;
use bevy::ecs::schedule::Schedules;
use bevy::prelude::{App, Commands, IntoScheduleConfigs, MinimalPlugins, Update};
use bevy_cef_core::prelude::{BinIpcEpoch, BinIpcNavigationRevision};
use vmux_layout::presentation::Layer as PresentationLayer;
use vmux_page::{PagePlacement, SiblingOrder};

#[test]
fn cached_native_frame_rejects_a_different_surface_navigation_opacity_or_bounds() {
    let frame = PaneFrame {
        left: 10.0,
        top: 20.0,
        width: 200.0,
        height: 100.0,
    };
    let cached = CachedNativeFrame {
        generation: 4,
        navigation_revision: 7,
        frame,
    };
    let visible = SurfacePresentation::Visible {
        frame,
        radius: 0.0,
        opacity: 1.0,
        all_corners: false,
        ring: crate::present::FocusRing::default(),
        order: Some(SiblingOrder::Front),
    };
    let bounds = wry::Rect {
        position: wry::dpi::LogicalPosition::new(10.0, 20.0).into(),
        size: wry::dpi::LogicalSize::new(200.0, 100.0).into(),
    };

    assert!(cached.matches(4, 7, visible, Some(bounds)));
    assert!(!cached.matches(5, 7, visible, Some(bounds)));
    assert!(!cached.matches(4, 8, visible, Some(bounds)));
    assert!(!cached.matches(4, 7, SurfacePresentation::Hidden, Some(bounds)));
    assert!(!cached.matches(4, 7, visible, None));
    let transparent = SurfacePresentation::Visible {
        frame,
        radius: 0.0,
        opacity: 0.0,
        all_corners: false,
        ring: crate::present::FocusRing::default(),
        order: Some(SiblingOrder::Front),
    };
    assert!(!cached.matches(4, 7, transparent, Some(bounds)));
    let stale_bounds = wry::Rect {
        position: wry::dpi::LogicalPosition::new(10.0, 20.0).into(),
        size: wry::dpi::LogicalSize::new(160.0, 100.0).into(),
    };
    assert!(!cached.matches(4, 7, visible, Some(stale_bounds)));
    let resized = SurfacePresentation::Visible {
        frame: PaneFrame {
            width: 160.0,
            ..frame
        },
        radius: 0.0,
        opacity: 1.0,
        all_corners: false,
        ring: crate::present::FocusRing::default(),
        order: Some(SiblingOrder::Front),
    };
    assert!(!cached.matches(4, 7, resized, Some(stale_bounds)));
}

fn despawn_restoring_surface(
    surfaces: bevy::prelude::Query<
        bevy::prelude::Entity,
        bevy::prelude::With<vmux_layout::hosted_page::SurfaceInteractionRestore>,
    >,
    mut commands: Commands,
) {
    for surface in &surfaces {
        commands.entity(surface).despawn();
    }
}

#[test]
fn interaction_restore_ignores_an_already_despawned_surface() {
    let mut app = App::new();
    app.init_non_send::<PageRenderer>().add_systems(
        Update,
        (despawn_restoring_surface, sync_surface_interaction).chain(),
    );
    let surface = app
        .world_mut()
        .spawn(vmux_layout::hosted_page::SurfaceInteractionRestore)
        .id();

    app.update();

    assert!(app.world().get_entity(surface).is_err());
}

#[test]
fn update_schedule_accepts_page_renderer_accesses() {
    let mut app = App::new();
    app.add_plugins(MacosBrowserPlugin);

    let mut schedules = app.world_mut().remove_resource::<Schedules>().unwrap();
    let mut update = schedules.remove(Update).unwrap();
    update.initialize(app.world_mut()).unwrap();
}

#[test]
fn pane_frame_rejects_a_surface_positioned_from_a_stale_parent_size() {
    let frame = PaneFrame {
        left: 0.0,
        top: 0.0,
        width: 1728.0,
        height: 1083.0,
    };
    let stale = wry::Rect {
        position: wry::dpi::LogicalPosition::new(0.0, -282.0).into(),
        size: wry::dpi::LogicalSize::new(1728.0, 1083.0).into(),
    };
    let settled = wry::Rect {
        position: wry::dpi::LogicalPosition::new(0.0, 0.0).into(),
        size: wry::dpi::LogicalSize::new(1728.0, 1083.0).into(),
    };

    assert!(!frame.matches(Some(stale)));
    assert!(frame.matches(Some(settled)));
}

#[test]
fn surface_settle_deadlines_are_independent_and_restart_for_new_targets() {
    let mut first = SurfaceHistory::default();
    let mut second = SurfaceHistory::default();
    let started = std::time::Instant::now();
    let later = started + SURFACE_SETTLE_TIMEOUT;
    assert!(first.retry(1, SurfacePresentation::Hidden, started));
    assert!(second.retry(1, SurfacePresentation::Hidden, later));
    assert!(!first.retry(1, SurfacePresentation::Hidden, later));
    assert!(second.retry(1, SurfacePresentation::Hidden, later));
    assert!(first.retry(2, SurfacePresentation::Hidden, later));
}

#[test]
fn surface_settle_worker_releases_ownership_on_teardown() {
    let wake = SurfaceSettleWake::default();
    wake.shared.0.lock().unwrap().deadline =
        Some(std::time::Instant::now() + std::time::Duration::from_secs(60));
    let lifetime = std::sync::Arc::downgrade(&wake.shared);
    wake.start();
    drop(wake);
    assert!(lifetime.upgrade().is_none());
}

struct HistoryFixture {
    app: App,
    surface: bevy::prelude::Entity,
}

impl HistoryFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((MinimalPlugins, SurfacePresentationPlugin))
            .init_resource::<vmux_setting::AppSettings>();
        let surface = app
            .world_mut()
            .spawn((
                HostedSurface {
                    placement: PagePlacement::Pane,
                    page: &const {
                        vmux_page::Page::pane("vmux://presentation-test", vmux_layout::ui::Page)
                    },
                    window: bevy::prelude::Entity::PLACEHOLDER,
                    url: "vmux://presentation-test".to_string(),
                },
                HostedSurfaceGeneration(1),
            ))
            .id();
        app.update();
        Self { app, surface }
    }

    fn retry(&mut self, now: std::time::Instant) -> bool {
        self.app
            .world_mut()
            .get_mut::<SurfaceHistory>(self.surface)
            .unwrap()
            .retry(1, SurfacePresentation::Hidden, now)
    }

    fn visible(opacity: f32) -> SurfacePresentation {
        SurfacePresentation::Visible {
            frame: PaneFrame {
                left: 0.0,
                top: 0.0,
                width: 100.0,
                height: 100.0,
            },
            radius: 0.0,
            opacity,
            all_corners: false,
            ring: crate::present::FocusRing::default(),
            order: None,
        }
    }

    fn applied(&mut self, generation: u64, presentation: SurfacePresentation) {
        self.app
            .world_mut()
            .get_mut::<SurfaceHistory>(self.surface)
            .unwrap()
            .applied = Some(AppliedSurfacePresentation {
            generation,
            presentation,
            settled: true,
        });
    }

    fn complete(&mut self, generation: u64, presentation: SurfacePresentation) {
        self.app.world_mut().trigger(PresentationCompleted {
            surface: self.surface,
            generation,
            presentation,
            pending: true,
            reusable: false,
            cached: false,
        });
        self.app.world_mut().flush();
    }

    fn ready(&self) -> bool {
        self.app
            .world()
            .get::<vmux_layout::hosted_page::SurfacePresentationReady>(self.surface)
            .is_some()
    }

    fn transitioned(&self) -> bool {
        self.app
            .world()
            .get::<vmux_layout::hosted_page::SurfaceTransitionReady>(self.surface)
            .is_some()
    }
}

#[test]
fn native_surface_reattachment_retires_its_settle_deadline() {
    let mut fixture = HistoryFixture::new();
    let started = std::time::Instant::now();
    assert!(fixture.retry(started));
    let generation = fixture
        .app
        .world_mut()
        .entity_mut(fixture.surface)
        .take::<HostedSurfaceGeneration>()
        .unwrap();
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.surface)
        .insert(generation);
    fixture.app.update();
    assert!(fixture.retry(started + SURFACE_SETTLE_TIMEOUT));
}

#[test]
fn settled_presentation_publishes_readiness_and_completed_transition() {
    let mut fixture = HistoryFixture::new();
    let presentation = HistoryFixture::visible(1.0);
    fixture.applied(1, presentation);
    fixture.complete(1, presentation);
    assert!(fixture.ready());
    assert!(fixture.transitioned());
}

#[test]
fn a_retired_generation_cannot_publish_readiness() {
    let mut fixture = HistoryFixture::new();
    let presentation = HistoryFixture::visible(1.0);
    fixture
        .app
        .world_mut()
        .entity_mut(fixture.surface)
        .insert(HostedSurfaceGeneration(2));
    fixture.applied(2, presentation);
    fixture.complete(1, presentation);
    assert!(!fixture.ready());
    assert!(!fixture.transitioned());
}

#[test]
fn an_earlier_target_cannot_complete_a_later_presentation() {
    let mut fixture = HistoryFixture::new();
    fixture.applied(1, HistoryFixture::visible(0.0));
    fixture.complete(1, HistoryFixture::visible(1.0));
    assert!(!fixture.ready());
    assert!(!fixture.transitioned());
}

#[test]
fn the_layout_is_asked_for_the_pointer_only_while_a_surface_of_its_own_is_up() {
    assert_eq!(
        Placement::pointer_order(
            PagePlacement::Layout,
            false,
            false,
            PresentationLayer::Current
        ),
        Some(SiblingOrder::Back)
    );
    assert_eq!(
        Placement::pointer_order(
            PagePlacement::Layout,
            true,
            false,
            PresentationLayer::Current
        ),
        Some(SiblingOrder::Front)
    );
    assert_eq!(
        Placement::pointer_order(
            PagePlacement::Modal,
            false,
            false,
            PresentationLayer::Current
        ),
        Some(SiblingOrder::Front)
    );
    assert_eq!(
        Placement::pointer_order(
            PagePlacement::Pane,
            false,
            false,
            PresentationLayer::Current
        ),
        Some(SiblingOrder::Front)
    );
    assert_eq!(
        Placement::pointer_order(PagePlacement::Pane, false, true, PresentationLayer::Current),
        Some(SiblingOrder::Front)
    );
    assert_eq!(
        Placement::pointer_order(PagePlacement::Pane, true, false, PresentationLayer::Current),
        Some(SiblingOrder::Back)
    );
    assert!(Placement::paints_in_front(PagePlacement::Layout));
}

#[test]
fn tab_transition_keeps_the_retained_surface_in_front() {
    assert_eq!(
        Placement::pointer_order(
            PagePlacement::Pane,
            false,
            true,
            PresentationLayer::Retained
        ),
        Some(SiblingOrder::Front)
    );
    assert_eq!(
        Placement::pointer_order(
            PagePlacement::Pane,
            false,
            true,
            PresentationLayer::Incoming
        ),
        Some(SiblingOrder::Back)
    );
}

#[test]
fn a_navigated_page_emits_from_its_new_url() {
    let (tx, rx) = async_channel::bounded(1);
    let metadata = PageMetadataMailbox::default();
    let outbox = PageOutbox {
        bin_ipc: tx,
        webview: bevy::prelude::Entity::PLACEHOLDER,
        generation: 3,
        page_url: std::rc::Rc::new(std::cell::RefCell::new("vmux://start/".to_string())),
        navigation_revision: std::rc::Rc::new(std::cell::Cell::new(1)),
        ipc_epoch: std::rc::Rc::new(std::cell::Cell::new(1)),
        metadata: PageMetadataSender(metadata),
        waker: PageWaker::from_proxy(None),
    };

    vmux_page::Outbox::set_page(&outbox, "vmux://sessions/claude");
    vmux_page::Outbox::send(&outbox, "event", &[1, 2, 3], 7, 9).unwrap();

    let emitted = rx.recv_blocking().unwrap();
    assert_eq!(emitted.page_url, "vmux://sessions/claude");
    assert_eq!(emitted.surface_generation, Some(3));
    assert_eq!(emitted.navigation_revision, Some(7));
    assert_eq!(emitted.ipc_epoch, Some(9));
}

#[test]
fn document_title_updates_an_internal_page_without_replacing_its_icon() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_systems(Update, apply_metadata);
    let metadata = PageMetadataMailbox::default();
    app.world_mut()
        .spawn(PageMetadataReceiver(metadata.clone()));
    let page = app
        .world_mut()
        .spawn((
            HostedSurfaceGeneration(4),
            BinIpcNavigationRevision(1),
            BinIpcEpoch(1),
            vmux_ecs::PageMetadata {
                title: "vmux://history/".to_string(),
                url: "vmux://history/".to_string(),
                icon: vmux_api::PageIcon::Builtin(vmux_api::BuiltinIcon::Clock),
                bg_color: None,
            },
        ))
        .id();
    let outbox = PageOutbox {
        bin_ipc: async_channel::unbounded().0,
        webview: page,
        generation: 4,
        page_url: std::rc::Rc::new(std::cell::RefCell::new("vmux://history/".to_string())),
        navigation_revision: std::rc::Rc::new(std::cell::Cell::new(1)),
        ipc_epoch: std::rc::Rc::new(std::cell::Cell::new(1)),
        metadata: PageMetadataSender(metadata),
        waker: PageWaker::from_proxy(None),
    };

    vmux_page::Outbox::set_title(&outbox, "History");
    vmux_page::Outbox::set_favicon(&outbox, "vmux://history/assets/favicons/history.svg");
    app.update();

    let metadata = app.world().get::<vmux_ecs::PageMetadata>(page).unwrap();
    assert_eq!(metadata.title, "History");
    assert_eq!(
        metadata.icon,
        vmux_api::PageIcon::Builtin(vmux_api::BuiltinIcon::Clock)
    );
}

#[test]
fn metadata_from_a_previous_subtree_route_is_rejected() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_systems(Update, apply_metadata);
    let mailbox = PageMetadataMailbox::default();
    app.world_mut().spawn(PageMetadataReceiver(mailbox.clone()));
    let page = app
        .world_mut()
        .spawn((
            HostedSurfaceGeneration(4),
            BinIpcNavigationRevision(2),
            BinIpcEpoch(1),
            vmux_ecs::PageMetadata {
                title: "Current".to_string(),
                url: "vmux://sessions/current".to_string(),
                ..Default::default()
            },
        ))
        .id();
    mailbox.send(PageMetadataUpdate {
        webview: page,
        generation: 4,
        navigation_revision: 2,
        ipc_epoch: 1,
        page_url: "vmux://sessions/previous".to_string(),
        title: Some("Previous".to_string()),
        favicon: None,
    });

    app.update();

    assert_eq!(
        app.world()
            .get::<vmux_ecs::PageMetadata>(page)
            .unwrap()
            .title,
        "Current"
    );
}

#[test]
fn metadata_from_a_previous_interaction_epoch_is_rejected() {
    let mut app = App::new();
    app.add_plugins(MinimalPlugins)
        .add_systems(Update, apply_metadata);
    let mailbox = PageMetadataMailbox::default();
    app.world_mut().spawn(PageMetadataReceiver(mailbox.clone()));
    let page = app
        .world_mut()
        .spawn((
            HostedSurfaceGeneration(4),
            BinIpcNavigationRevision(2),
            BinIpcEpoch(2),
            vmux_ecs::PageMetadata {
                title: "Current".to_string(),
                url: "vmux://sessions/current".to_string(),
                ..Default::default()
            },
        ))
        .id();
    mailbox.send(PageMetadataUpdate {
        webview: page,
        generation: 4,
        navigation_revision: 2,
        ipc_epoch: 1,
        page_url: "vmux://sessions/current".to_string(),
        title: Some("Previous".to_string()),
        favicon: None,
    });

    app.update();

    assert_eq!(
        app.world()
            .get::<vmux_ecs::PageMetadata>(page)
            .unwrap()
            .title,
        "Current"
    );
}

#[test]
fn simulator_page_accepts_its_frame_request() {
    let request = SimulatorFrameRequest::parse(
        "vmux://simulator/__simulator-frame?port=58352&capability=0123456789abcdef0123456789abcdef&after=42",
        "vmux://simulator/",
    )
    .unwrap()
    .unwrap();

    assert_eq!(request.port, 58352);
    assert_eq!(request.capability, "0123456789abcdef0123456789abcdef");
    assert_eq!(request.after, 42);
}

#[test]
fn simulator_frame_response_preserves_generation_and_body() {
    let response =
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nX-Vmux-Generation: 42\r\n\r\nabc".to_vec();

    let frame = SimulatorFrame::decode(response, 41).unwrap();

    assert_eq!(frame.generation, 42);
    assert_eq!(frame.bytes, b"abc");
}

#[test]
fn other_pages_cannot_request_simulator_frames() {
    let request = SimulatorFrameRequest::parse(
        "vmux://simulator/__simulator-frame?port=58352&capability=0123456789abcdef0123456789abcdef&after=42",
        "vmux://start/",
    );

    assert_eq!(
        request.err(),
        Some("simulator frames are unavailable to this page")
    );
}

#[test]
fn malformed_simulator_frame_requests_are_rejected() {
    for request_url in [
        "vmux://simulator/__simulator-frame?port=0&capability=0123456789abcdef0123456789abcdef",
        "vmux://simulator/__simulator-frame?port=not-a-port&capability=0123456789abcdef0123456789abcdef",
        "vmux://simulator/__simulator-frame?port=58352&capability=too-short",
        "https://simulator/__simulator-frame?port=58352&capability=0123456789abcdef0123456789abcdef",
    ] {
        assert!(
            SimulatorFrameRequest::parse(request_url, "vmux://simulator/").is_err(),
            "{request_url}"
        );
    }
}

#[test]
fn normal_assets_are_not_simulator_frame_requests() {
    assert!(matches!(
        SimulatorFrameRequest::parse("vmux://simulator/assets/index.css", "vmux://simulator/"),
        Ok(None)
    ));
}

#[test]
fn simulator_frame_requests_use_the_documents_same_origin_host() {
    assert!(
        SimulatorFrameRequest::parse(
            "vmux://start/__simulator-frame?port=58352&capability=0123456789abcdef0123456789abcdef&after=42",
            "vmux://simulator/",
        )
        .unwrap()
        .is_some()
    );
}
