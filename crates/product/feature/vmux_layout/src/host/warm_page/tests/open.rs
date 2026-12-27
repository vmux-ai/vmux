use std::time::Duration;

use bevy_app::prelude::*;
use bevy_ecs::prelude::*;
use bevy_ecs::system::RunSystemOnce;
use bevy_time::prelude::*;
use vmux_cef::prelude::HostWindow;
use vmux_ecs::page::{HostHistory, HostedPage, HostsPage, PagePlugin, PageReady, PrewarmPage};
use vmux_ecs::{
    PageIdentity, PageMetadata, PageNavigation, PageOpenHandled, PageOpenId, PageOpenTask,
};
use vmux_flex::prelude::Visibility;

use crate::PendingWebviewReveal;
use crate::cef::Browser;
use crate::hosted_page::{
    HostedPagePlugin, Surface, SurfaceHandoff, SurfacePaintReady, SurfacePresentationReady,
    SurfaceTransitionReady,
};
use crate::stack::Stack;

use super::super::{PrewarmPagesPlugin, RendererPool, WarmPageSpare};

#[derive(Resource, Default)]
struct ReadyEvents(Vec<Entity>);

fn record_ready(trigger: On<vmux_ecs::UiPageReady>, mut events: ResMut<ReadyEvents>) {
    events.0.push(trigger.event().page);
}

#[test]
fn renderer_pool_claims_ready_pages_once_inside_the_target_window() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin));
    let window_a = app.world_mut().spawn_empty().id();
    let window_b = app.world_mut().spawn_empty().id();
    let root_a = app
        .world_mut()
        .spawn((HostWindow(window_a), crate::window::WindowHost(window_a)))
        .id();
    let root_b = app
        .world_mut()
        .spawn((HostWindow(window_b), crate::window::WindowHost(window_b)))
        .id();
    let stack_a = app.world_mut().spawn(ChildOf(root_a)).id();
    let stack_b = app.world_mut().spawn(ChildOf(root_b)).id();
    let ready_a = app
        .world_mut()
        .spawn((
            WarmPageSpare { url: "file://" },
            PageReady {},
            ChildOf(root_a),
        ))
        .id();
    let ready_b = app
        .world_mut()
        .spawn((
            WarmPageSpare { url: "file://" },
            PageReady {},
            ChildOf(root_b),
        ))
        .id();
    let cold = app
        .world_mut()
        .spawn((WarmPageSpare { url: "file://" }, ChildOf(root_a)))
        .id();
    let mut requests = Vec::new();
    for stack in [stack_a, stack_b] {
        let id = PageOpenId::new();
        app.world_mut()
            .entity_mut(stack)
            .insert(PageNavigation::new(id));
        requests.push(
            app.world_mut()
                .spawn(PageOpenTask {
                    id,
                    stack,
                    url: "file://".into(),
                    request_id: None,
                })
                .id(),
        );
    }
    let claims = app
        .world_mut()
        .run_system_once(move |mut pools: ParamSet<(RendererPool, RendererPool)>| {
            [
                pools.p0().take("file://", requests[0]),
                pools.p1().take("file://", requests[0]),
                pools.p1().take("file://", requests[1]),
            ]
        })
        .unwrap();
    assert_eq!(claims, [Some(ready_a), None, Some(ready_b)]);
    assert!(app.world().get::<WarmPageSpare>(cold).is_some());
}

#[test]
fn renderer_only_pools_leave_page_open_work_to_the_feature() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        PrewarmPagesPlugin,
    ));
    app.world_mut()
        .spawn(PrewarmPage::renderer("file://", "Code", 2));
    let request = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation::new(request)).id();
    let task = app
        .world_mut()
        .spawn(PageOpenTask {
            id: request,
            stack,
            url: "file:///work/README.md".to_string(),
            request_id: None,
        })
        .id();
    app.update();
    assert!(app.world().get::<PageOpenHandled>(task).is_none());
}

#[test]
fn registered_page_claims_ready_spare() {
    let mut app = App::new();
    app.init_resource::<ReadyEvents>()
        .add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_observer(record_ready)
        .add_plugins(PrewarmPagesPlugin);
    app.world_mut().spawn(PrewarmPage::host(
        "history",
        "vmux://history/",
        "History",
        1,
    ));
    let navigation = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation::new(navigation)).id();
    let spare = app
        .world_mut()
        .spawn((
            WarmPageSpare {
                url: "vmux://history/",
            },
            PageReady {},
            PageIdentity::from("stale history"),
            PageMetadata {
                url: "vmux://history/".to_string(),
                ..Default::default()
            },
        ))
        .id();
    let task = app
        .world_mut()
        .spawn(PageOpenTask {
            id: navigation,
            stack,
            url: "vmux://history/2026-10-23".to_string(),
            request_id: None,
        })
        .id();

    app.update();

    assert_eq!(
        app.world()
            .get::<ChildOf>(spare)
            .map(|child| child.parent()),
        Some(stack)
    );
    assert!(app.world().get::<WarmPageSpare>(spare).is_none());
    assert!(app.world().get::<PendingWebviewReveal>(spare).is_none());
    assert_eq!(
        app.world().get::<Visibility>(spare),
        Some(&Visibility::Hidden)
    );
    assert_eq!(
        app.world().get::<PageMetadata>(spare).unwrap().url,
        "vmux://history/2026-10-23"
    );
    assert!(app.world().get::<PageMetadata>(stack).is_none());
    assert_eq!(app.world().resource::<ReadyEvents>().0, [spare]);
    assert!(app.world().get::<PageOpenHandled>(task).is_some());
    assert!(app.world().get::<HostHistory>(stack).is_some());
    assert!(app.world().get::<PageIdentity>(spare).is_none());
    let now = app.world().resource::<Time>().elapsed();
    assert!(
        app.world()
            .get::<SurfaceHandoff>(spare)
            .is_some_and(|handoff| {
                now + Duration::from_secs(10)
                    >= handoff.started_at.saturating_add(SurfaceHandoff::TIMEOUT)
            })
    );
}

#[test]
fn claimed_spare_is_not_opened_again_by_the_hosted_page_handler() {
    let mut app = App::new();
    app.add_plugins((
        (bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin),
        vmux_ecs::UiIpcPlugin,
        PagePlugin,
        PrewarmPagesPlugin,
        HostedPagePlugin,
    ));
    app.world_mut()
        .spawn(PrewarmPage::host("git", "git://", "Git", 1));
    app.world_mut().spawn(HostedPage::subtree("git://", "Git"));
    let navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn((Stack::bundle(), PageNavigation::new(navigation)))
        .id();
    let spare = app
        .world_mut()
        .spawn((
            Browser,
            HostsPage,
            Surface::new("git://"),
            WarmPageSpare { url: "git://" },
            PageReady {},
            PageMetadata {
                url: "git://".to_string(),
                ..Default::default()
            },
        ))
        .id();
    app.world_mut().spawn(PageOpenTask {
        id: navigation,
        stack,
        url: "git://repository".to_string(),
        request_id: None,
    });

    app.update();

    let children = app.world().get::<Children>(stack).unwrap();
    let surfaces = children
        .iter()
        .filter(|child| app.world().get::<Browser>(*child).is_some())
        .collect::<Vec<_>>();
    assert_eq!(surfaces, [spare]);
}

#[test]
fn registered_page_reuses_an_existing_family_surface_before_a_spare() {
    let mut app = App::new();
    app.init_resource::<ReadyEvents>()
        .add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_observer(record_ready)
        .add_plugins(PrewarmPagesPlugin);
    app.world_mut().spawn(PrewarmPage::host(
        "projects",
        "vmux://projects/",
        "Projects",
        1,
    ));
    let navigation = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation::new(navigation)).id();
    let existing = app
        .world_mut()
        .spawn((
            Browser,
            HostsPage,
            Surface::new("vmux://projects/"),
            PageReady {},
            PageIdentity::from("stale project"),
            PageMetadata {
                url: "vmux://projects/".to_string(),
                ..Default::default()
            },
            ChildOf(stack),
        ))
        .id();
    let spare = app
        .world_mut()
        .spawn((
            Browser,
            HostsPage,
            Surface::new("vmux://projects/"),
            WarmPageSpare {
                url: "vmux://projects/",
            },
            PageReady {},
            PageMetadata {
                url: "vmux://projects/".to_string(),
                ..Default::default()
            },
        ))
        .id();
    app.world_mut().spawn(PageOpenTask {
        id: navigation,
        stack,
        url: "vmux://projects/github.com/vmux-ai/vmux".to_string(),
        request_id: None,
    });

    app.update();

    assert_eq!(
        app.world().get::<PageMetadata>(existing).unwrap().url,
        "vmux://projects/github.com/vmux-ai/vmux"
    );
    assert!(app.world().get::<WarmPageSpare>(spare).is_some());
    assert!(
        app.world()
            .get::<SurfaceHandoff>(existing)
            .is_some_and(|handoff| handoff.retain_visible)
    );
    assert!(app.world().get::<PageIdentity>(existing).is_none());
    assert_eq!(app.world().resource::<ReadyEvents>().0, [existing]);
}

#[test]
fn registered_page_retargets_a_pending_family_surface() {
    let mut app = App::new();
    app.init_resource::<ReadyEvents>()
        .add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_observer(record_ready)
        .add_plugins(PrewarmPagesPlugin);
    app.world_mut()
        .spawn(PrewarmPage::host("git", "git://", "Git", 1));
    let previous_navigation = PageOpenId::new();
    let stack = app
        .world_mut()
        .spawn(PageNavigation::new(previous_navigation))
        .id();
    let existing = app
        .world_mut()
        .spawn((
            Browser,
            HostsPage,
            Surface::new("git://"),
            SurfaceHandoff::new(Vec::new(), previous_navigation, 0, Duration::ZERO),
            SurfacePaintReady,
            SurfacePresentationReady,
            SurfaceTransitionReady,
            PageMetadata {
                url: "git://repository/main".to_string(),
                ..Default::default()
            },
            ChildOf(stack),
        ))
        .id();
    let navigation = PageOpenId::new();
    app.world_mut()
        .entity_mut(stack)
        .insert(PageNavigation::new(navigation));
    app.world_mut().spawn(PageOpenTask {
        id: navigation,
        stack,
        url: "git://repository/vmx-226".to_string(),
        request_id: None,
    });

    app.update();

    let browsers = app
        .world()
        .get::<Children>(stack)
        .unwrap()
        .iter()
        .filter(|child| app.world().get::<Browser>(*child).is_some())
        .collect::<Vec<_>>();
    assert_eq!(browsers, [existing]);
    assert_eq!(
        app.world().get::<PageMetadata>(existing).unwrap().url,
        "git://repository/vmx-226"
    );
    let navigation = app.world().get::<PageNavigation>(stack).unwrap();
    assert!(
        app.world()
            .get::<SurfaceHandoff>(existing)
            .is_some_and(
                |handoff| vmux_ecs::PageNavigationOps(*navigation).matches(handoff.navigation)
            )
    );
    assert!(app.world().get::<SurfacePaintReady>(existing).is_none());
    assert!(
        app.world()
            .get::<SurfacePresentationReady>(existing)
            .is_none()
    );
    assert!(
        app.world()
            .get::<SurfaceTransitionReady>(existing)
            .is_none()
    );
}

#[test]
fn latest_same_frame_registered_open_is_the_only_task_claimed() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_plugins(PrewarmPagesPlugin);
    app.world_mut()
        .spawn(PrewarmPage::host("git", "git://", "Git", 0));
    let stale = PageOpenId::new();
    let latest = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation::new(latest)).id();
    let stale_task = app
        .world_mut()
        .spawn(PageOpenTask {
            id: stale,
            stack,
            url: "git://repository/main".into(),
            request_id: None,
        })
        .id();
    let latest_task = app
        .world_mut()
        .spawn(PageOpenTask {
            id: latest,
            stack,
            url: "git://repository/vmx-226".into(),
            request_id: None,
        })
        .id();

    app.update();

    assert!(app.world().get::<PageOpenHandled>(stale_task).is_none());
    assert!(app.world().get::<PageOpenHandled>(latest_task).is_some());
    let surface = app.world().get::<Children>(stack).unwrap()[0];
    assert_eq!(
        app.world().get::<PageMetadata>(surface).unwrap().url,
        "git://repository/vmx-226"
    );
}

#[test]
fn registered_page_without_pool_opens_cold() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_plugins(PrewarmPagesPlugin);
    app.world_mut().spawn(PrewarmPage::host(
        "history",
        "vmux://history/",
        "History",
        0,
    ));
    let navigation = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation::new(navigation)).id();
    let task = app
        .world_mut()
        .spawn(PageOpenTask {
            id: navigation,
            stack,
            url: "vmux://history/2026-10-23".to_string(),
            request_id: None,
        })
        .id();

    app.update();

    assert!(app.world().get::<PageOpenHandled>(task).is_some());
    let pages = app
        .world_mut()
        .query_filtered::<(&ChildOf, &PageMetadata), (With<Browser>, With<HostsPage>)>()
        .iter(app.world())
        .filter(|(child, _)| child.parent() == stack)
        .map(|(_, page)| page.url.clone())
        .collect::<Vec<_>>();
    assert_eq!(pages, ["vmux://history/2026-10-23"]);
    let surface = app.world().get::<Children>(stack).unwrap()[0];
    assert_eq!(
        app.world().get::<Visibility>(surface),
        Some(&Visibility::Hidden)
    );
}

#[test]
fn exact_prewarm_leaves_descendant_routes_for_their_owner() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_plugins(PrewarmPagesPlugin);
    app.world_mut()
        .spawn(PrewarmPage::exact("vmux://sessions/", "Sessions", 1));
    let stack = app.world_mut().spawn_empty().id();
    let task = app
        .world_mut()
        .spawn(PageOpenTask {
            id: PageOpenId::new(),
            stack,
            url: "vmux://sessions/session-1".to_string(),
            request_id: None,
        })
        .id();

    app.update();

    assert!(app.world().get::<PageOpenHandled>(task).is_none());
    assert!(app.world().get::<PageMetadata>(stack).is_none());
}

#[test]
fn exact_prewarm_keeps_a_descendant_surface_while_activating_its_spare() {
    let mut app = App::new();
    app.add_plugins((bevy_app::TaskPoolPlugin::default(), bevy_time::TimePlugin))
        .add_plugins(PrewarmPagesPlugin);
    app.world_mut()
        .spawn(PrewarmPage::exact("vmux://sessions/", "Sessions", 1));
    let stack = app.world_mut().spawn_empty().id();
    let existing = app
        .world_mut()
        .spawn((
            Browser,
            HostsPage,
            Surface::new("vmux://sessions/"),
            PageMetadata {
                url: "vmux://sessions/session-1".to_string(),
                ..Default::default()
            },
            ChildOf(stack),
        ))
        .id();
    let spare = app
        .world_mut()
        .spawn((
            WarmPageSpare {
                url: "vmux://sessions/",
            },
            PageReady {},
            PageMetadata {
                url: "vmux://sessions/".to_string(),
                ..Default::default()
            },
        ))
        .id();
    let navigation = PageOpenId::new();
    app.world_mut()
        .entity_mut(stack)
        .insert(PageNavigation::new(navigation));
    app.world_mut().spawn(PageOpenTask {
        id: navigation,
        stack,
        url: "vmux://sessions/".to_string(),
        request_id: None,
    });

    app.update();

    assert_eq!(
        app.world().get::<PageMetadata>(existing).unwrap().url,
        "vmux://sessions/session-1"
    );
    assert!(app.world().get::<SurfaceHandoff>(spare).is_some());
    assert_eq!(app.world().get::<ChildOf>(spare).unwrap().parent(), stack);
}
