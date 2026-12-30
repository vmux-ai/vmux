use super::resolve::PageResolvePlugin;
use super::*;
use vmux_cef::core::prelude::WebviewRendererTerminatedEvent;
use vmux_contract::layout::pane::Pane;
use vmux_contract::layout::stack::{ActiveStack, LocalActiveStackBundle, Stack, StackBundle};
use vmux_contract::layout::surface::{Browser, Current, SurfaceBlocked};
use vmux_contract::layout::tab::Retiring;
use vmux_ecs::channel::ChannelSender;
use vmux_ecs::{PageOpenId, PageOpenTarget};

#[test]
fn active_target_never_reuses_a_retiring_stack() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        PageResolvePlugin,
    ));
    let pane = app.world_mut().spawn(Pane).id();
    let retiring = app
        .world_mut()
        .spawn((StackBundle::default(), Retiring, ChildOf(pane)))
        .id();
    app.world_mut()
        .spawn(LocalActiveStackBundle::from(ActiveStack {
            tab: None,
            pane: Some(pane),
            stack: Some(retiring),
        }));
    app.world_mut().write_message(PageOpenRequest {
        target: PageOpenTarget::ActiveStack,
        url: "https://example.com".into(),
        request_id: None,
    });

    app.update();

    let world = app.world_mut();
    let mut tasks = world.query::<&PageOpenTask>();
    let task = tasks.single(world).expect("one open task");
    assert_ne!(task.stack, retiring);
    assert_eq!(
        world
            .get::<ChildOf>(task.stack)
            .map(|parent| parent.parent()),
        Some(pane)
    );
}

#[test]
fn latest_same_frame_page_open_owns_restore() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        PageResolvePlugin,
    ));
    let stack = app.world_mut().spawn((Stack::default(), PageRestore)).id();
    for url in ["vmux://sessions/first", "vmux://sessions/second"] {
        app.world_mut().write_message(PageOpenRequest {
            target: PageOpenTarget::Stack(stack),
            url: url.into(),
            request_id: None,
        });
    }

    app.update();

    let world = app.world_mut();
    let mut restored = world.query_filtered::<&PageOpenTask, With<PageRestore>>();
    let restored = restored.iter(world).collect::<Vec<_>>();
    assert_eq!(restored.len(), 1);
    assert_eq!(restored[0].url, "vmux://sessions/second");
    assert!(world.get::<PageRestore>(stack).is_none());
}

#[test]
fn superseded_task_does_not_remove_a_newer_restore_owner() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        PageResolvePlugin,
    ));
    let stale = PageOpenId::new();
    let current = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((PageNavigation(current), PageRestore))
        .id();
    let task = app
        .world_mut()
        .spawn(PageOpenTask {
            id: stale,
            stack,
            url: "vmux://projects/".into(),
            request_id: None,
        })
        .id();

    app.update();

    assert!(app.world().get_entity(task).is_err());
    assert!(app.world().get::<PageRestore>(stack).is_some());
}

#[test]
fn page_open_is_canceled_when_its_stack_is_gone() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        PageResolvePlugin,
    ));
    let task = app
        .world_mut()
        .spawn(PageOpenTask {
            id: PageOpenId::new(),
            stack: Entity::PLACEHOLDER,
            url: "vmux://sessions/".into(),
            request_id: Some([7; 16]),
        })
        .id();

    app.update();

    assert!(app.world().get_entity(task).is_err());
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<vmux_transport::ServiceRequest>>()
            .drain()
            .count(),
        1
    );
}

#[test]
fn page_open_is_canceled_when_its_navigation_is_missing() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        PageResolvePlugin,
    ));
    let stack = app.world_mut().spawn(Stack::default()).id();
    let task = app
        .world_mut()
        .spawn(PageOpenTask {
            id: PageOpenId::new(),
            stack,
            url: "vmux://sessions/".into(),
            request_id: Some([8; 16]),
        })
        .id();

    app.update();

    assert!(app.world().get_entity(task).is_err());
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<vmux_transport::ServiceRequest>>()
            .drain()
            .count(),
        1
    );
}

#[test]
fn page_open_snapshot_waits_for_its_requested_surface() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_message::<PendingNavigationUpdate>()
        .add_message::<vmux_transport::ServiceRequest>()
        .add_systems(Update, respond_open_tasks);
    let request = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((StackBundle::default(), PageNavigation(request)))
        .id();
    let old_surface = app.world_mut().spawn((Browser, ChildOf(stack))).id();
    app.world_mut().entity_mut(stack).insert(Current {
        surface: Some(old_surface),
        metadata: PageMetadata::default(),
    });
    let task = app
        .world_mut()
        .spawn((
            PageOpenTask {
                id: request,
                stack,
                url: "vmux://projects/".into(),
                request_id: Some([9; 16]),
            },
            PageOpenHandled,
            PageOpenAwaitSnapshot {
                started: std::time::Duration::ZERO,
            },
        ))
        .id();

    app.update();

    assert!(app.world().get_entity(task).is_ok());
    assert_eq!(
        app.world_mut()
            .resource_mut::<Messages<PendingNavigationUpdate>>()
            .drain()
            .count(),
        0
    );
}

#[test]
fn renderer_recovery_uses_bounded_exponential_backoff() {
    let now = std::time::Instant::now();
    let first = RendererRecovery::from((None, now));
    assert_eq!(
        first.retry_at.unwrap().duration_since(now),
        std::time::Duration::from_millis(250)
    );

    let second = RendererRecovery::from((Some(&first), now));
    assert_eq!(
        second.retry_at.unwrap().duration_since(now),
        std::time::Duration::from_millis(500)
    );

    let third = RendererRecovery::from((Some(&second), now));
    assert_eq!(
        third.retry_at.unwrap().duration_since(now),
        std::time::Duration::from_secs(1)
    );

    let exhausted = RendererRecovery::from((Some(&third), now));
    assert!(exhausted.exhausted);
    assert!(exhausted.retry_at.is_none());
}

#[test]
fn renderer_recovery_resets_after_a_stable_window() {
    let started = std::time::Instant::now();
    let previous = RendererRecovery::from((None, started));
    let recovered =
        RendererRecovery::from((Some(&previous), started + RendererRecovery::RESET_AFTER));

    assert_eq!(recovered.attempts, 1);
    assert!(!recovered.exhausted);
}

#[test]
fn exhausted_renderer_under_non_stack_parent_does_not_attach_error_page() {
    let (tx, rx) = ChannelSender::unbounded();
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_ecs::time::TimePlugin,
        PagePlugin,
    ))
    .insert_resource(WebviewRendererTerminatedReceiver(rx.0));

    let non_stack_parent = app.world_mut().spawn_empty().id();
    let webview = app
        .world_mut()
        .spawn((
            ChildOf(non_stack_parent),
            PageMetadata {
                url: "https://example.com".into(),
                ..Default::default()
            },
        ))
        .id();

    for _ in 0..4 {
        tx.send(WebviewRendererTerminatedEvent {
            webview,
            status: 1,
            error_code: 9,
            error: "crashed".into(),
        })
        .unwrap();
        app.update();
    }

    assert!(
        app.world()
            .get::<PageNavigation>(non_stack_parent)
            .is_none()
    );
    assert!(app.world().get::<SurfaceBlocked>(webview).is_none());
    let browsers = app
        .world_mut()
        .query::<&Browser>()
        .iter(app.world())
        .count();
    assert_eq!(browsers, 0);
}

#[test]
fn cef_attach_request_for_despawned_stack_does_not_panic_or_spawn_browser() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_ecs::time::TimePlugin,
        PagePlugin,
    ));

    let stack = app.world_mut().spawn(Stack::default()).id();
    app.world_mut().entity_mut(stack).despawn();
    app.world_mut().write_message(CefPageAttachRequest {
        stack,
        url: "https://example.com".into(),
        title: "Example".into(),
        bg_color: None,
    });

    app.update();

    let browsers = app
        .world_mut()
        .query::<&Browser>()
        .iter(app.world())
        .count();
    assert_eq!(browsers, 0);
}

#[test]
fn navigation_url_policy_rejects_disallowed_schemes() {
    for allowed in [
        "https://example.com",
        "http://127.0.0.1:3000/app",
        "file:///tmp/demo.html",
        "vmux://settings/",
        "git://repo/commit/abc",
        "about:blank",
    ] {
        assert!(
            bool::from(attach::NavigationUrlPolicy(allowed)),
            "{allowed}"
        );
    }
    for blocked in [
        "javascript:alert(1)",
        "JavaScript:void(0)",
        "data:text/html,<script>alert(1)</script>",
        "vbscript://evil",
        "https://example.com/\nfoo",
    ] {
        assert!(
            !bool::from(attach::NavigationUrlPolicy(blocked)),
            "{blocked}"
        );
    }
}
