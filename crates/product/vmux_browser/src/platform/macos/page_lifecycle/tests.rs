use super::super::native_focus::HostedSurfaceGeneration;
use super::{OpenPageDropdown, PageLifecyclePlugin, PageLifecycleSet};
use crate::present::PaneFrame;
use bevy::prelude::{
    App, Commands, IntoScheduleConfigs, Local, MinimalPlugins, On, Res, ResMut, Resource, Update,
};
use bevy_cef::core::prelude::{BinIpcEpoch, BinIpcNavigationRevision};
use vmux_page::LifecycleUpdate;
use vmux_webview::mailbox::{
    PageLifecycleEnvelope, PageLifecycleMailbox, PageLifecycleReceiver, PageMetadataMailbox,
    PageMetadataReceiver, PageMetadataUpdate,
};

#[derive(Default, Resource)]
struct ReadyEvents(usize);

#[test]
fn a_handoff_waits_for_the_frame_from_its_new_navigation() {
    let mut app = App::new();
    app.init_resource::<OpenPageDropdown>().add_plugins((
        crate::native_history::NativeHistoryPlugin,
        PageLifecyclePlugin,
    ));
    let mailbox = PageLifecycleMailbox::default();
    app.world_mut().spawn(PageLifecycleReceiver(mailbox));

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
            crate::HostedPageLifecycle {
                navigation_revision: 2,
                frame_revision_applied: 1,
                frames_applied: 2,
                hydration_frame_count: Some(2),
                ..Default::default()
            },
            handoff,
            bevy::prelude::ChildOf(stack),
        ))
        .id();

    app.update();
    assert!(
        app.world()
            .get::<vmux_layout::hosted_page::SurfacePaintReady>(page)
            .is_none()
    );

    app.world_mut()
        .get_mut::<crate::HostedPageLifecycle>(page)
        .unwrap()
        .frame_revision_applied = 2;
    app.update();
    assert!(
        app.world()
            .get::<vmux_layout::hosted_page::SurfacePaintReady>(page)
            .is_none()
    );

    app.world_mut()
        .get_mut::<crate::HostedPageLifecycle>(page)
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

#[derive(Resource)]
struct LifecycleSender(PageLifecycleMailbox);

fn record_ready(_: On<vmux_ecs::UiPageReady>, mut events: ResMut<ReadyEvents>) {
    events.0 += 1;
}

fn queue_ready_surface(
    mut commands: Commands,
    sender: Res<LifecycleSender>,
    mut queued: Local<bool>,
) {
    if *queued {
        return;
    }
    *queued = true;
    let page = commands
        .spawn((
            HostedSurfaceGeneration(4),
            BinIpcEpoch(1),
            BinIpcNavigationRevision(1),
            crate::HostedPageLifecycle::default(),
        ))
        .id();
    sender.0.send(PageLifecycleEnvelope {
        at: std::time::Instant::now(),
        webview: page,
        generation: 4,
        navigation_revision: 1,
        ipc_epoch: 1,
        update: LifecycleUpdate::Ready(1),
    });
}

#[test]
fn first_paint_survives_an_interaction_epoch_change_before_mount_delivery() {
    let mut app = App::new();
    app.init_resource::<ReadyEvents>()
        .init_resource::<OpenPageDropdown>()
        .add_plugins((
            crate::native_history::NativeHistoryPlugin,
            PageLifecyclePlugin,
        ))
        .add_observer(record_ready);
    let lifecycle = PageLifecycleMailbox::default();
    app.world_mut()
        .spawn(PageLifecycleReceiver(lifecycle.clone()));
    let page = app
        .world_mut()
        .spawn((
            HostedSurfaceGeneration(4),
            BinIpcEpoch(2),
            BinIpcNavigationRevision(1),
            crate::HostedPageLifecycle::default(),
        ))
        .id();
    lifecycle.send(PageLifecycleEnvelope {
        at: std::time::Instant::now(),
        webview: page,
        generation: 4,
        navigation_revision: 1,
        ipc_epoch: 1,
        update: LifecycleUpdate::Mounted,
    });
    lifecycle.send(PageLifecycleEnvelope {
        at: std::time::Instant::now(),
        webview: page,
        generation: 4,
        navigation_revision: 1,
        ipc_epoch: 2,
        update: LifecycleUpdate::Ready(1),
    });

    app.update();

    assert_eq!(app.world().resource::<ReadyEvents>().0, 1);
    let state = app.world().get::<crate::HostedPageLifecycle>(page).unwrap();
    assert!(
        !(state.navigation_revision > 0
            && state.frame_revision_painted >= state.navigation_revision)
    );
    for update in [
        LifecycleUpdate::FrameDelivered(1),
        LifecycleUpdate::FrameApplied(1),
        LifecycleUpdate::FramePainted(1),
    ] {
        lifecycle.send(PageLifecycleEnvelope {
            at: std::time::Instant::now(),
            webview: page,
            generation: 4,
            navigation_revision: 1,
            ipc_epoch: 2,
            update,
        });
    }
    app.update();

    let state = app.world().get::<crate::HostedPageLifecycle>(page).unwrap();
    assert!(
        state.navigation_revision > 0 && state.frame_revision_painted >= state.navigation_revision
    );
}

#[test]
fn stale_ready_does_not_activate_a_new_navigation() {
    let mut app = App::new();
    app.init_resource::<ReadyEvents>()
        .init_resource::<OpenPageDropdown>()
        .add_plugins((
            crate::native_history::NativeHistoryPlugin,
            PageLifecyclePlugin,
        ))
        .add_observer(record_ready);
    let lifecycle = PageLifecycleMailbox::default();
    app.world_mut()
        .spawn(PageLifecycleReceiver(lifecycle.clone()));
    let page = app
        .world_mut()
        .spawn((
            HostedSurfaceGeneration(4),
            BinIpcEpoch(1),
            BinIpcNavigationRevision(2),
            crate::HostedPageLifecycle::default(),
        ))
        .id();

    lifecycle.send(PageLifecycleEnvelope {
        at: std::time::Instant::now(),
        webview: page,
        generation: 4,
        navigation_revision: 1,
        ipc_epoch: 1,
        update: LifecycleUpdate::Ready(1),
    });
    app.update();
    assert_eq!(app.world().resource::<ReadyEvents>().0, 0);

    lifecycle.send(PageLifecycleEnvelope {
        at: std::time::Instant::now(),
        webview: page,
        generation: 4,
        navigation_revision: 2,
        ipc_epoch: 1,
        update: LifecycleUpdate::Ready(2),
    });
    app.update();
    assert_eq!(app.world().resource::<ReadyEvents>().0, 1);
}

#[test]
fn document_reload_advances_the_authoritative_navigation_revision() {
    let mut app = App::new();
    app.init_resource::<ReadyEvents>()
        .init_resource::<OpenPageDropdown>()
        .add_plugins((
            crate::native_history::NativeHistoryPlugin,
            PageLifecyclePlugin,
        ))
        .add_observer(record_ready);
    let lifecycle = PageLifecycleMailbox::default();
    app.world_mut()
        .spawn(PageLifecycleReceiver(lifecycle.clone()));
    let page = app
        .world_mut()
        .spawn((
            HostedSurfaceGeneration(4),
            BinIpcEpoch(1),
            BinIpcNavigationRevision(1),
            crate::HostedPageLifecycle::default(),
            vmux_layout::Loading,
        ))
        .id();
    lifecycle.send(PageLifecycleEnvelope {
        at: std::time::Instant::now(),
        webview: page,
        generation: 4,
        navigation_revision: 2,
        ipc_epoch: 1,
        update: LifecycleUpdate::Navigated(2),
    });
    lifecycle.send(PageLifecycleEnvelope {
        at: std::time::Instant::now(),
        webview: page,
        generation: 4,
        navigation_revision: 1,
        ipc_epoch: 1,
        update: LifecycleUpdate::Ready(1),
    });
    app.update();
    assert!(app.world().get::<vmux_layout::Loading>(page).is_some());
    assert_eq!(app.world().resource::<ReadyEvents>().0, 0);

    lifecycle.send(PageLifecycleEnvelope {
        at: std::time::Instant::now(),
        webview: page,
        generation: 4,
        navigation_revision: 2,
        ipc_epoch: 1,
        update: LifecycleUpdate::Ready(2),
    });

    app.update();

    assert_eq!(
        app.world().get::<BinIpcNavigationRevision>(page).unwrap().0,
        2
    );
    assert_eq!(app.world().resource::<ReadyEvents>().0, 1);
    assert!(app.world().get::<vmux_layout::Loading>(page).is_none());
}

#[test]
fn newer_navigation_rejects_stale_lifecycle_in_the_same_batch() {
    let mut app = App::new();
    app.init_resource::<ReadyEvents>()
        .init_resource::<OpenPageDropdown>()
        .add_plugins((
            crate::native_history::NativeHistoryPlugin,
            PageLifecyclePlugin,
        ))
        .add_observer(record_ready);
    let lifecycle = PageLifecycleMailbox::default();
    app.world_mut()
        .spawn(PageLifecycleReceiver(lifecycle.clone()));
    let page = app
        .world_mut()
        .spawn((
            HostedSurfaceGeneration(4),
            BinIpcEpoch(1),
            BinIpcNavigationRevision(1),
            crate::HostedPageLifecycle::default(),
        ))
        .id();
    lifecycle.send(PageLifecycleEnvelope {
        at: std::time::Instant::now(),
        webview: page,
        generation: 4,
        navigation_revision: 1,
        ipc_epoch: 1,
        update: LifecycleUpdate::Ready(1),
    });
    lifecycle.send(PageLifecycleEnvelope {
        at: std::time::Instant::now(),
        webview: page,
        generation: 4,
        navigation_revision: 2,
        ipc_epoch: 1,
        update: LifecycleUpdate::Navigated(2),
    });
    lifecycle.send(PageLifecycleEnvelope {
        at: std::time::Instant::now(),
        webview: page,
        generation: 4,
        navigation_revision: 2,
        ipc_epoch: 1,
        update: LifecycleUpdate::Ready(2),
    });

    app.update();

    assert_eq!(
        app.world().get::<BinIpcNavigationRevision>(page).unwrap().0,
        2
    );
    assert_eq!(app.world().resource::<ReadyEvents>().0, 1);
}

#[test]
fn exhausted_frame_recovery_fails_the_surface_handoff() {
    let mut app = App::new();
    app.init_resource::<OpenPageDropdown>().add_plugins((
        crate::native_history::NativeHistoryPlugin,
        PageLifecyclePlugin,
    ));
    let lifecycle = PageLifecycleMailbox::default();
    app.world_mut()
        .spawn(PageLifecycleReceiver(lifecycle.clone()));
    let page = app
        .world_mut()
        .spawn((
            HostedSurfaceGeneration(4),
            BinIpcEpoch(1),
            BinIpcNavigationRevision(1),
            crate::HostedPageLifecycle::default(),
            vmux_layout::hosted_page::SurfaceHandoff::new(
                Vec::new(),
                vmux_ecs::PageOpenId::default(),
                0,
                std::time::Duration::ZERO,
            ),
        ))
        .id();
    lifecycle.send(PageLifecycleEnvelope {
        at: std::time::Instant::now(),
        webview: page,
        generation: 4,
        navigation_revision: 1,
        ipc_epoch: 1,
        update: LifecycleUpdate::FrameFailed(1),
    });

    app.update();

    assert!(
        app.world()
            .get::<vmux_layout::hosted_page::SurfaceHandoffFailed>(page)
            .is_some()
    );
}

#[test]
fn lifecycle_mailbox_preserves_all_interactions_in_order() {
    let lifecycle = PageLifecycleMailbox::default();
    let first = bevy::prelude::Entity::from_bits(1);
    let second = bevy::prelude::Entity::from_bits(2);
    for webview in [first, second] {
        lifecycle.send(PageLifecycleEnvelope {
            at: std::time::Instant::now(),
            webview,
            generation: 1,
            navigation_revision: 1,
            ipc_epoch: 1,
            update: LifecycleUpdate::DropdownOpened,
        });
    }
    let mut batches = Vec::new();
    let mut interactions = Vec::new();

    lifecycle.drain_into(&mut batches, &mut interactions);

    assert_eq!(
        interactions
            .iter()
            .map(|interaction| interaction.webview)
            .collect::<Vec<_>>(),
        vec![first, second]
    );
}

#[test]
fn ready_waits_for_the_surface_components_queued_in_the_same_frame() {
    let mut app = App::new();
    let lifecycle = PageLifecycleMailbox::default();
    app.init_resource::<ReadyEvents>()
        .init_resource::<OpenPageDropdown>()
        .insert_resource(LifecycleSender(lifecycle.clone()))
        .add_observer(record_ready)
        .add_plugins((
            crate::native_history::NativeHistoryPlugin,
            PageLifecyclePlugin,
        ))
        .add_systems(
            Update,
            (queue_ready_surface, bevy::ecs::schedule::ApplyDeferred)
                .chain()
                .before(PageLifecycleSet::Apply),
        );
    app.world_mut().spawn(PageLifecycleReceiver(lifecycle));

    app.update();

    assert_eq!(app.world().resource::<ReadyEvents>().0, 1);
}

#[test]
fn native_document_timestamps_preserve_only_a_later_history_gesture() {
    for begin_after_document in [false, true] {
        let mut fixture = HistoryLifecycleFixture::new();
        let at = std::time::Instant::now();
        let begin = if begin_after_document {
            at + std::time::Duration::from_millis(32)
        } else {
            at
        };
        fixture.wheel(begin);
        fixture.send(
            4,
            1,
            7,
            at + std::time::Duration::from_millis(16),
            LifecycleUpdate::Mounted,
        );
        fixture.send(
            4,
            1,
            7,
            at + std::time::Duration::from_millis(33),
            LifecycleUpdate::HistoryRequested(vmux_page::HistoryDirection::Back),
        );
        let events = fixture.events();
        let expected = if begin_after_document {
            vec![crate::NavigationRequest::surface(
                fixture.surface,
                crate::NavigationOperation::Back,
            )]
        } else {
            Vec::new()
        };
        assert_eq!(events, expected);
    }
}

#[test]
fn old_native_history_requests_and_stale_document_generations_cannot_consume_new_input() {
    for stale in 0..4 {
        let mut fixture = HistoryLifecycleFixture::new();
        let at = std::time::Instant::now();
        fixture.wheel(at + std::time::Duration::from_millis(32));
        match stale {
            0 => fixture.send(
                5,
                1,
                7,
                at + std::time::Duration::from_millis(40),
                LifecycleUpdate::Mounted,
            ),
            1 => fixture.send(
                4,
                1,
                8,
                at + std::time::Duration::from_millis(40),
                LifecycleUpdate::Mounted,
            ),
            2 => fixture.send(
                4,
                0,
                7,
                at + std::time::Duration::from_millis(40),
                LifecycleUpdate::Mounted,
            ),
            3 => fixture.send(
                4,
                1,
                7,
                at + std::time::Duration::from_millis(16),
                LifecycleUpdate::HistoryRequested(vmux_page::HistoryDirection::Back),
            ),
            _ => unreachable!(),
        }
        assert!(fixture.events().is_empty());
        fixture.send(
            4,
            1,
            7,
            at + std::time::Duration::from_millis(41),
            LifecycleUpdate::HistoryRequested(vmux_page::HistoryDirection::Back),
        );
        assert_eq!(
            fixture.events(),
            vec![crate::NavigationRequest::surface(
                fixture.surface,
                crate::NavigationOperation::Back
            )]
        );
    }
}

#[test]
fn native_navigation_and_document_batches_keep_history_correlated_to_the_new_revision() {
    let mut fixture = HistoryLifecycleFixture::new();
    let at = std::time::Instant::now();
    fixture.send(
        4,
        2,
        7,
        at + std::time::Duration::from_millis(16),
        LifecycleUpdate::Navigated(2),
    );
    fixture.send(
        4,
        2,
        7,
        at + std::time::Duration::from_millis(24),
        LifecycleUpdate::Mounted,
    );
    fixture.send(
        4,
        1,
        7,
        at + std::time::Duration::from_millis(48),
        LifecycleUpdate::Mounted,
    );
    fixture.wheel(at + std::time::Duration::from_millis(32));
    fixture.send(
        4,
        2,
        7,
        at + std::time::Duration::from_millis(33),
        LifecycleUpdate::HistoryRequested(vmux_page::HistoryDirection::Back),
    );
    assert_eq!(
        fixture.events(),
        vec![crate::NavigationRequest::surface(
            fixture.surface,
            crate::NavigationOperation::Back
        )]
    );
}

#[test]
fn metadata_from_a_previous_subtree_route_is_rejected() {
    let mut app = App::new();
    app.add_plugins((
        MinimalPlugins,
        crate::native_history::NativeHistoryPlugin,
        PageLifecyclePlugin,
    ));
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
    app.add_plugins((
        MinimalPlugins,
        crate::native_history::NativeHistoryPlugin,
        PageLifecyclePlugin,
    ));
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

struct HistoryLifecycleFixture {
    app: App,
    mailbox: PageLifecycleMailbox,
    window: bevy::prelude::Entity,
    surface: bevy::prelude::Entity,
    requests: bevy::ecs::message::MessageCursor<crate::NavigationRequest>,
}

impl HistoryLifecycleFixture {
    fn new() -> Self {
        let mailbox = PageLifecycleMailbox::default();
        let mut app = App::new();
        app.add_plugins((
            crate::native_history::NativeHistoryPlugin,
            PageLifecyclePlugin,
        ))
        .add_message::<crate::NavigationRequest>();
        app.world_mut()
            .spawn(PageLifecycleReceiver(mailbox.clone()));
        let window = app.world_mut().spawn(bevy::window::Window::default()).id();
        let stack = app
            .world_mut()
            .spawn((
                bevy_cef::prelude::HostWindow(window),
                vmux_layout::window::WindowHost(window),
            ))
            .id();
        let surface = app
            .world_mut()
            .spawn((
                vmux_layout::Browser,
                PaneFrame {
                    left: 10.0,
                    top: 20.0,
                    width: 200.0,
                    height: 100.0,
                },
                bevy::prelude::ChildOf(stack),
                HostedSurfaceGeneration(4),
                BinIpcNavigationRevision(1),
                BinIpcEpoch(7),
                crate::HostedPageLifecycle::default(),
            ))
            .id();
        app.world_mut()
            .entity_mut(stack)
            .insert(vmux_layout::page_slot::Current::new(
                Some(surface),
                vmux_ecs::PageMetadata::default(),
            ));
        app.update();
        Self {
            app,
            mailbox,
            window,
            surface,
            requests: Default::default(),
        }
    }

    fn wheel(&mut self, at: std::time::Instant) {
        self.app
            .world_mut()
            .write_message(vmux_input::NativeWheelInput {
                window: Some(self.window),
                position: bevy::prelude::Vec2::new(50.0, 50.0),
                delta: bevy::prelude::Vec2::new(-240.0, 0.0),
                phase: vmux_input::WheelPhase::Begin,
                at,
                has_native_event: true,
                precise: true,
                modifiers: Default::default(),
            });
    }

    fn send(
        &self,
        generation: u64,
        navigation_revision: u64,
        ipc_epoch: u64,
        at: std::time::Instant,
        update: LifecycleUpdate,
    ) {
        self.mailbox.send(PageLifecycleEnvelope {
            webview: self.surface,
            generation,
            navigation_revision,
            ipc_epoch,
            at,
            update,
        });
    }

    fn events(&mut self) -> Vec<crate::NavigationRequest> {
        self.app.update();
        self.requests
            .read(
                self.app
                    .world()
                    .resource::<bevy::prelude::Messages<crate::NavigationRequest>>(),
            )
            .copied()
            .collect()
    }
}
