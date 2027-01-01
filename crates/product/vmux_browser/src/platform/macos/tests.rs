use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::time::{Duration, Instant};

use bevy_app::prelude::{App, Update};
use bevy_ecs::message::Messages;
use bevy_ecs::prelude::{Commands, Entity, IntoScheduleConfigs, Query, With};
use bevy_ecs::schedule::Schedules;
use vmux_cef::core::prelude::{BinIpcEpoch, BinIpcNavigationRevision};
use vmux_contract::layout::LayoutSettings;
use vmux_contract::layout::surface::{
    SurfaceInteractionRestore, SurfacePresentationReady, SurfaceTransitionReady,
};
use vmux_contract::layout::tab::Layer as PresentationLayer;
use vmux_contract::overlay::PopupDismissRequest;
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::time::{Clock, Deadline, DeadlineScheduler, TimePlugin};
use vmux_page::webview::mailbox::{
    PageConsoleSender, PageLifecycleReceiver, PageMetadataReceiver, PageMetadataSender,
};
use vmux_page::{PagePlacement, SiblingOrder};
use wry::dpi::{LogicalPosition, LogicalSize};

use super::MacosBrowserPlugin;
use super::embedder::{PageOutbox, PageRenderDirty, PageRenderDirtySender, PageWaker};
use super::native_focus::{HostedSurface, HostedSurfaceGeneration};
use super::page_lifecycle::PageLifecyclePlugin;
use super::presentation::{PointerOrder, PresentationCompleted, SurfacePresentationPlugin};
use super::renderer::PageRendererPlugin;
use super::simulator_frame::{SimulatorFrame, SimulatorFrameRequest};
use super::surface_state::{
    AppliedSurfacePresentation, CachedNativeFrame, SURFACE_SETTLE_TIMEOUT, SurfaceHistory,
    SurfacePresentation, SurfaceSettleAttempt, SurfaceSettleDeadline,
};
use crate::present::PaneFrame;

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
        position: LogicalPosition::new(10.0, 20.0).into(),
        size: LogicalSize::new(200.0, 100.0).into(),
    };

    assert!(cached == (4, 7, visible, Some(bounds)));
    assert!(cached != (5, 7, visible, Some(bounds)));
    assert!(cached != (4, 8, visible, Some(bounds)));
    assert!(cached != (4, 7, SurfacePresentation::Hidden, Some(bounds)));
    assert!(cached != (4, 7, visible, None));
    let transparent = SurfacePresentation::Visible {
        frame,
        radius: 0.0,
        opacity: 0.0,
        all_corners: false,
        ring: crate::present::FocusRing::default(),
        order: Some(SiblingOrder::Front),
    };
    assert!(cached != (4, 7, transparent, Some(bounds)));
    let stale_bounds = wry::Rect {
        position: LogicalPosition::new(10.0, 20.0).into(),
        size: LogicalSize::new(160.0, 100.0).into(),
    };
    assert!(cached != (4, 7, visible, Some(stale_bounds)));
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
    assert!(cached != (4, 7, resized, Some(stale_bounds)));
}

fn despawn_restoring_surface(
    surfaces: Query<Entity, With<SurfaceInteractionRestore>>,
    mut commands: Commands,
) {
    for surface in &surfaces {
        commands.entity(surface).despawn();
    }
}

#[test]
fn interaction_restore_ignores_an_already_despawned_surface() {
    let mut app = App::new();
    app.add_plugins((
        crate::native_history::NativeHistoryPlugin,
        PageLifecyclePlugin,
    ))
    .add_systems(
        Update,
        despawn_restoring_surface.before(super::page_lifecycle::PageLifecycleSet::Interaction),
    );
    app.world_mut().spawn((
        PageLifecycleReceiver(ChannelSender::unbounded().1),
        PageMetadataReceiver(ChannelSender::unbounded().1),
    ));
    let surface = app.world_mut().spawn(SurfaceInteractionRestore).id();

    app.update();

    assert!(app.world().get_entity(surface).is_err());
}

#[test]
fn update_schedule_accepts_page_renderer_accesses() {
    let mut app = App::new();
    app.add_plugins((
        TimePlugin,
        crate::native_history::NativeHistoryPlugin,
        MacosBrowserPlugin,
    ));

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
        position: LogicalPosition::new(0.0, -282.0).into(),
        size: LogicalSize::new(1728.0, 1083.0).into(),
    };
    let settled = wry::Rect {
        position: LogicalPosition::new(0.0, 0.0).into(),
        size: LogicalSize::new(1728.0, 1083.0).into(),
    };

    assert!(frame != stale);
    assert!(frame == settled);
}

#[test]
fn surface_settle_deadlines_are_independent_and_restart_for_new_targets() {
    let mut first = SurfaceHistory::default();
    let mut second = SurfaceHistory::default();
    let started = Instant::now();
    let later = started + SURFACE_SETTLE_TIMEOUT;
    let should_retry = |attempt: &mut Option<SurfaceSettleAttempt>,
                        generation: u64,
                        presentation: SurfacePresentation,
                        now: Instant| {
        match attempt.as_mut() {
            Some(current)
                if current.generation == generation && current.presentation == presentation =>
            {
                now.saturating_duration_since(current.started) < SURFACE_SETTLE_TIMEOUT
            }
            _ => {
                *attempt = Some(SurfaceSettleAttempt {
                    generation,
                    presentation,
                    started: now,
                });
                true
            }
        }
    };
    assert!(should_retry(
        &mut first.attempt,
        1,
        SurfacePresentation::Hidden,
        started
    ));
    assert!(should_retry(
        &mut second.attempt,
        1,
        SurfacePresentation::Hidden,
        later
    ));
    assert!(!should_retry(
        &mut first.attempt,
        1,
        SurfacePresentation::Hidden,
        later
    ));
    assert!(should_retry(
        &mut second.attempt,
        1,
        SurfacePresentation::Hidden,
        later
    ));
    assert!(should_retry(
        &mut first.attempt,
        2,
        SurfacePresentation::Hidden,
        later
    ));
}

#[test]
fn surface_settle_deadline_is_canceled_on_surface_teardown() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        TimePlugin,
        SurfacePresentationPlugin,
    ));
    app.world_mut().spawn(LayoutSettings::default());
    let clock = app.world().resource::<Clock>().clone();
    let entity = app
        .world_mut()
        .spawn(Deadline::<SurfaceSettleDeadline>::from((
            &clock,
            Duration::from_secs(60),
        )))
        .id();
    assert_eq!(
        usize::from(
            &app.world()
                .iter_entities()
                .find_map(|entity| entity.get::<DeadlineScheduler>())
                .expect("deadline scheduler")
                .0
        ),
        1
    );
    app.world_mut().despawn(entity);
    assert_eq!(
        usize::from(
            &app.world()
                .iter_entities()
                .find_map(|entity| entity.get::<DeadlineScheduler>())
                .expect("deadline scheduler")
                .0
        ),
        0
    );
}

struct HistoryFixture {
    app: App,
    surface: Entity,
}

impl HistoryFixture {
    fn new() -> Self {
        let mut app = App::new();
        app.add_plugins((
            (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
            TimePlugin,
            SurfacePresentationPlugin,
        ));
        app.world_mut().spawn(LayoutSettings::default());
        let surface = app
            .world_mut()
            .spawn((
                HostedSurface {
                    placement: PagePlacement::Pane,
                    page: &const {
                        const TEST_PAGE: vmux_page::PageComponent = || panic!("unused test page");
                        vmux_page::Page {
                            url: "vmux://presentation-test",
                            component: TEST_PAGE,
                            ..vmux_page::Page::DEFAULT
                        }
                    },
                    window: Entity::PLACEHOLDER,
                    url: "vmux://presentation-test".to_string(),
                },
                HostedSurfaceGeneration(1),
            ))
            .id();
        app.update();
        Self { app, surface }
    }

    fn retry(&mut self, now: Instant) -> bool {
        let mut history = self
            .app
            .world_mut()
            .get_mut::<SurfaceHistory>(self.surface)
            .unwrap();
        match history.attempt.as_mut() {
            Some(current)
                if current.generation == 1
                    && current.presentation == SurfacePresentation::Hidden =>
            {
                now.saturating_duration_since(current.started) < SURFACE_SETTLE_TIMEOUT
            }
            _ => {
                history.attempt = Some(SurfaceSettleAttempt {
                    generation: 1,
                    presentation: SurfacePresentation::Hidden,
                    started: now,
                });
                true
            }
        }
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
            .get::<SurfacePresentationReady>(self.surface)
            .is_some()
    }

    fn transitioned(&self) -> bool {
        self.app
            .world()
            .get::<SurfaceTransitionReady>(self.surface)
            .is_some()
    }
}

#[test]
fn native_surface_reattachment_retires_its_settle_deadline() {
    let mut fixture = HistoryFixture::new();
    let started = Instant::now();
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
        PointerOrder::from((
            PagePlacement::Layout,
            false,
            false,
            PresentationLayer::Current,
        ))
        .0,
        Some(SiblingOrder::Back)
    );
    assert_eq!(
        PointerOrder::from((
            PagePlacement::Layout,
            true,
            false,
            PresentationLayer::Current,
        ))
        .0,
        Some(SiblingOrder::Front)
    );
    assert_eq!(
        PointerOrder::from((
            PagePlacement::Modal,
            false,
            false,
            PresentationLayer::Current,
        ))
        .0,
        Some(SiblingOrder::Front)
    );
    assert_eq!(
        PointerOrder::from((
            PagePlacement::Pane,
            false,
            false,
            PresentationLayer::Current,
        ))
        .0,
        Some(SiblingOrder::Front)
    );
    assert_eq!(
        PointerOrder::from((PagePlacement::Pane, false, true, PresentationLayer::Current,)).0,
        Some(SiblingOrder::Front)
    );
    assert_eq!(
        PointerOrder::from((PagePlacement::Pane, true, false, PresentationLayer::Current,)).0,
        Some(SiblingOrder::Back)
    );
}

#[test]
fn tab_transition_keeps_the_retained_surface_in_front() {
    assert_eq!(
        PointerOrder::from((
            PagePlacement::Pane,
            false,
            true,
            PresentationLayer::Retained,
        ))
        .0,
        Some(SiblingOrder::Front)
    );
    assert_eq!(
        PointerOrder::from((
            PagePlacement::Pane,
            false,
            true,
            PresentationLayer::Incoming,
        ))
        .0,
        Some(SiblingOrder::Back)
    );
}

#[test]
fn a_navigated_page_emits_from_its_new_url() {
    let (tx, rx) = ChannelSender::bounded(1);
    let (metadata_tx, _metadata_rx) = ChannelSender::unbounded();
    let outbox = vmux_page::Outbox::from(PageOutbox {
        bin_ipc: tx,
        webview: Entity::PLACEHOLDER,
        generation: 3,
        page_url: Rc::new(RefCell::new("vmux://start/".to_string())),
        navigation_revision: Rc::new(Cell::new(1)),
        ipc_epoch: Rc::new(Cell::new(1)),
        metadata: PageMetadataSender(metadata_tx),
        console: PageConsoleSender(ChannelSender::unbounded().0),
        waker: PageWaker::from((None, None)),
    });

    if let Some(on_page) = &outbox.on_page {
        on_page("vmux://sessions/claude");
    }
    (outbox.send)("event", &[1, 2, 3], 7, 9).unwrap();

    let emitted = rx.try_recv().unwrap();
    assert_eq!(emitted.page_url, "vmux://sessions/claude");
    assert_eq!(emitted.surface_generation, Some(3));
    assert_eq!(emitted.navigation_revision, Some(7));
    assert_eq!(emitted.ipc_epoch, Some(9));
}

#[test]
fn document_title_updates_an_internal_page_without_replacing_its_icon() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        crate::native_history::NativeHistoryPlugin,
        PageLifecyclePlugin,
    ));
    let (metadata_tx, metadata_rx) = ChannelSender::unbounded();
    app.world_mut().spawn(PageMetadataReceiver(metadata_rx));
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
    let outbox = vmux_page::Outbox::from(PageOutbox {
        bin_ipc: ChannelSender::unbounded().0,
        webview: page,
        generation: 4,
        page_url: Rc::new(RefCell::new("vmux://history/".to_string())),
        navigation_revision: Rc::new(Cell::new(1)),
        ipc_epoch: Rc::new(Cell::new(1)),
        metadata: PageMetadataSender(metadata_tx),
        console: PageConsoleSender(ChannelSender::unbounded().0),
        waker: PageWaker::from((None, None)),
    });

    if let Some(on_title) = &outbox.on_title {
        on_title("History");
    }
    if let Some(on_favicon) = &outbox.on_favicon {
        on_favicon("vmux://history/assets/favicons/history.svg");
    }
    app.update();

    let metadata = app.world().get::<vmux_ecs::PageMetadata>(page).unwrap();
    assert_eq!(metadata.title, "History");
    assert_eq!(
        metadata.icon,
        vmux_api::PageIcon::Builtin(vmux_api::BuiltinIcon::Clock)
    );
}

#[test]
fn simulator_page_accepts_its_frame_request() {
    let request = SimulatorFrameRequest::try_from((
        "vmux://simulator/__simulator-frame?port=58352&capability=0123456789abcdef0123456789abcdef&after=42",
        "vmux://simulator/",
    ))
    .unwrap();

    assert_eq!(request.port, 58352);
    assert_eq!(request.capability, "0123456789abcdef0123456789abcdef");
    assert_eq!(request.after, 42);
}

#[test]
fn simulator_frame_response_preserves_generation_and_body() {
    let response =
        b"HTTP/1.1 200 OK\r\nContent-Length: 3\r\nX-Vmux-Generation: 42\r\n\r\nabc".to_vec();

    let frame = SimulatorFrame::try_from((response, 41)).unwrap();

    assert_eq!(frame.generation, 42);
    assert_eq!(frame.bytes, b"abc");
}

#[test]
fn other_pages_cannot_request_simulator_frames() {
    let request = SimulatorFrameRequest::try_from((
        "vmux://simulator/__simulator-frame?port=58352&capability=0123456789abcdef0123456789abcdef&after=42",
        "vmux://start/",
    ));

    assert_eq!(
        request.err(),
        Some(Some("simulator frames are unavailable to this page"))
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
            matches!(
                SimulatorFrameRequest::try_from((request_url, "vmux://simulator/")),
                Err(Some(_))
            ),
            "{request_url}"
        );
    }
}

#[test]
fn normal_assets_are_not_simulator_frame_requests() {
    assert!(matches!(
        SimulatorFrameRequest::try_from(("vmux://simulator/assets/index.css", "vmux://simulator/")),
        Err(None)
    ));
}

#[test]
fn simulator_frame_requests_use_the_documents_same_origin_host() {
    assert!(
        SimulatorFrameRequest::try_from((
            "vmux://start/__simulator-frame?port=58352&capability=0123456789abcdef0123456789abcdef&after=42",
            "vmux://simulator/",
        ))
        .is_ok()
    );
}

#[test]
fn page_waker_routes_dirty_entities_through_ecs_channel_with_dedup() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        super::native_focus::NativeFocusPlugin,
        PageRendererPlugin,
    ))
    .add_message::<PopupDismissRequest>()
    .init_non_send::<vmux_page::WryWebViews>();
    app.world_mut().spawn(vmux_contract::ResolvedColorScheme(
        vmux_contract::ResolvedScheme::Light,
    ));
    let page_a = app.world_mut().spawn_empty().id();
    let page_b = app.world_mut().spawn_empty().id();
    let dirty_sender = app.world().resource::<PageRenderDirtySender>().clone();
    let root_waker = PageWaker::from((None, Some(&dirty_sender)));
    let waker_a = PageWaker::from((&root_waker, page_a));
    let waker_b = PageWaker::from((&root_waker, page_b));

    waker_a.task.wake_by_ref();
    waker_a.task.wake_by_ref();
    waker_b.task.wake_by_ref();
    app.update();

    let messages = app.world().resource::<Messages<PageRenderDirty>>();
    let mut cursor = messages.get_cursor();
    let drained: Vec<_> = cursor.read(messages).map(|dirty| dirty.0).collect();
    assert_eq!(drained, vec![page_a, page_b]);
}
