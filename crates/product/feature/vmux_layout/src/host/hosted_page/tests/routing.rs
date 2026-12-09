use bevy::ecs::message::Messages;
use bevy::prelude::*;
use vmux_api::{BuiltinIcon, PageIcon};
use vmux_ecs::page::{
    HostHistory, HostHistoryDelta, HostHistoryStep, HostedPage, HostsPage, PageManifest,
    PagePlacement, PagePlugin, PageReady, PageReuse,
};
use vmux_ecs::{
    PageIdentity, PageMetadata, PageNavigation, PageOpenHandled, PageOpenId, PageOpenRequest,
    PageOpenTarget, PageOpenTask,
};

use crate::PendingWebviewReveal;
use crate::cef::Browser;
use crate::stack::Stack;

use super::super::{
    HostedPagePlugin, HostedUiManifest, HostedUiPlugin, SurfaceHandoff, SurfacePaintReady,
    SurfacePresentationReady, sync_hosted_view,
};

#[derive(Component, Default)]
struct HostedView;

#[test]
fn hosted_ui_registration_preserves_exact_and_subtree_route_scopes() {
    for subtree in [false, true] {
        let page = PageManifest {
            route: "vmux://debug/",
            url: "vmux://debug/",
            asset_host: "debug",
            owns_subtree: subtree,
            title: "Debug",
            title_message_id: None,
            replaces_command: None,
            keywords: &[],
            icon: None,
            command_bar: true,
            startup: false,
            reports_title: false,
            placement: PagePlacement::DEFAULT,
        };
        let mut app = App::new();
        app.add_plugins(HostedUiPlugin::<HostedView>::new(page));
        let mut hosts = app.world_mut().query::<&HostedPage>();
        assert!(
            hosts
                .iter(app.world())
                .any(|host| vmux_ecs::page::HostedPageOps(host).answers_for("vmux://debug/"))
        );
        assert_eq!(
            hosts
                .iter(app.world())
                .any(|host| vmux_ecs::page::HostedPageOps(host).answers_for("vmux://debug/panel")),
            subtree,
        );
        assert!(
            !hosts.iter(app.world()).any(
                |host| vmux_ecs::page::HostedPageOps(host).answers_for("vmux://debugger/panel")
            )
        );
    }
}

#[test]
fn hosted_marker_tracks_the_page_that_the_view_currently_hosts() {
    let page = PageManifest {
        route: "vmux://services/",
        url: "vmux://services/",
        asset_host: "services",
        owns_subtree: false,
        title: "Services",
        title_message_id: None,
        replaces_command: None,
        keywords: &[],
        icon: None,
        command_bar: true,
        startup: false,
        reports_title: false,
        placement: PagePlacement::DEFAULT,
    };
    let mut app = App::new();
    app.insert_resource(HostedUiManifest::<HostedView>::new(page))
        .add_systems(Update, sync_hosted_view::<HostedView>);
    let view = app
        .world_mut()
        .spawn((
            HostsPage,
            PageMetadata {
                url: "vmux://services/".into(),
                ..Default::default()
            },
        ))
        .id();

    app.update();
    assert!(app.world().get::<HostedView>(view).is_some());

    app.world_mut().get_mut::<PageMetadata>(view).unwrap().url = "git://".into();
    app.update();
    assert!(app.world().get::<HostedView>(view).is_none());
}

#[test]
fn a_trailing_slash_does_not_decide_which_page_was_asked_for() {
    let page = HostedPage::page("vmux://debug/", "Debug");

    assert!(vmux_ecs::page::HostedPageOps(&page).answers_for("vmux://debug/"));
    assert!(vmux_ecs::page::HostedPageOps(&page).answers_for("vmux://debug"));
}

#[test]
fn a_longer_url_is_a_different_page() {
    let page = HostedPage::page("vmux://debug/", "Debug");

    assert!(!vmux_ecs::page::HostedPageOps(&page).answers_for("vmux://debugger/"));
    assert!(!vmux_ecs::page::HostedPageOps(&page).answers_for("vmux://debug/panel"));
}

#[test]
fn a_subtree_page_claims_descendants_without_claiming_a_sibling() {
    let page = HostedPage::subtree("vmux://debug/", "Debug");

    assert!(vmux_ecs::page::HostedPageOps(&page).answers_for("vmux://debug/panel"));
    assert!(!vmux_ecs::page::HostedPageOps(&page).answers_for("vmux://debugger/"));
}

#[test]
fn matching_ignores_query_and_fragment_without_widening_the_subtree() {
    let page = HostedPage::subtree("vmux://debug/", "Debug");

    assert!(
        vmux_ecs::page::HostedPageOps(&page).answers_for("vmux://debug/?section=input#keyboard")
    );
    assert!(
        vmux_ecs::page::HostedPageOps(&page)
            .answers_for("vmux://debug/panel?section=input#keyboard")
    );
    assert!(!vmux_ecs::page::HostedPageOps(&page).answers_for("vmux://debugger/?section=input"));
}

#[test]
fn an_exact_page_wins_over_a_parent_subtree() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, HostedPagePlugin));
    app.world_mut()
        .spawn(HostedPage::subtree("vmux://tools/", "Tools"));
    app.world_mut()
        .spawn(HostedPage::page("vmux://tools/extensions", "Extensions"));
    let navigation = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation::new(navigation)).id();
    app.world_mut().spawn(PageOpenTask {
        id: navigation,
        stack,
        url: "vmux://tools/extensions".into(),
        request_id: None,
    });

    app.update();

    let surface = app.world().get::<Children>(stack).unwrap()[0];
    assert_eq!(
        app.world().get::<PageMetadata>(surface).unwrap().title,
        "Extensions"
    );
}

#[test]
fn page_manifest_icon_reaches_opened_stack() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, HostedPagePlugin));
    app.world_mut().spawn((
        HostedPage::subtree("vmux://simulator/", "Simulator"),
        PageManifest {
            route: "vmux://simulator/",
            url: "vmux://simulator/",
            asset_host: "simulator",
            owns_subtree: true,
            title: "Simulator",
            title_message_id: None,
            replaces_command: None,
            keywords: &[],
            icon: Some(BuiltinIcon::Smartphone),
            command_bar: true,
            startup: false,
            reports_title: false,
            placement: PagePlacement::DEFAULT,
        },
    ));
    let navigation = PageOpenId::new();
    let stack = app.world_mut().spawn(PageNavigation::new(navigation)).id();
    app.world_mut().spawn(PageOpenTask {
        id: navigation,
        stack,
        url: "vmux://simulator/ios/27.0/iPhone%2017%20Pro".into(),
        request_id: None,
    });

    app.update();

    let surface = app.world().get::<Children>(stack).unwrap()[0];
    let metadata = app.world().get::<PageMetadata>(surface).unwrap();
    assert_eq!(metadata.title, "Simulator");
    assert_eq!(metadata.icon, PageIcon::Builtin(BuiltinIcon::Smartphone));
    assert_eq!(metadata.url, "vmux://simulator/ios/27.0/iPhone%2017%20Pro");
}

#[test]
fn hosted_pages_keep_back_forward_history_on_the_stack() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, PagePlugin, HostedPagePlugin))
        .add_message::<PageOpenRequest>();
    app.world_mut()
        .spawn(HostedPage::subtree("vmux://projects/", "Projects"));
    let stack = app.world_mut().spawn(Stack::default()).id();
    for url in ["vmux://projects/", "vmux://projects/vmux-cloud"] {
        let navigation = PageOpenId::new();
        app.world_mut()
            .entity_mut(stack)
            .insert(PageNavigation::new(navigation));
        app.world_mut().spawn(PageOpenTask {
            id: navigation,
            stack,
            url: url.to_string(),
            request_id: None,
        });
        app.update();
        let surface = app
            .world()
            .get::<Children>(stack)
            .unwrap()
            .iter()
            .find(|child| app.world().get::<SurfaceHandoff>(*child).is_some())
            .unwrap();
        app.world_mut().entity_mut(surface).insert((
            PageReady {},
            SurfacePaintReady,
            SurfacePresentationReady,
        ));
        app.update();
        app.update();
    }

    let history = app.world().get::<HostHistory>(stack).unwrap();
    assert!(vmux_ecs::page::HostHistoryOps(history).can_go_back());
    app.world_mut().write_message(HostHistoryStep {
        webview: stack,
        delta: HostHistoryDelta::Back,
    });
    app.update();

    let requests = app
        .world_mut()
        .resource_mut::<Messages<PageOpenRequest>>()
        .drain()
        .collect::<Vec<_>>();
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0].url, "vmux://projects/");
    assert!(matches!(requests[0].target, PageOpenTarget::Stack(entity) if entity == stack));
}

#[test]
fn hosted_navigation_reuses_the_rendering_surface() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, PagePlugin, HostedPagePlugin))
        .add_message::<PageOpenRequest>();
    app.world_mut()
        .spawn(HostedPage::subtree("vmux://sessions/", "Sessions"));
    let stack = app.world_mut().spawn(Stack::default()).id();

    let open = |app: &mut App, url: &str| {
        let navigation = PageOpenId::new();
        app.world_mut()
            .entity_mut(stack)
            .insert(PageNavigation::new(navigation));
        app.world_mut().spawn(PageOpenTask {
            id: navigation,
            stack,
            url: url.to_string(),
            request_id: None,
        });
        app.update();
        app.update();
        app.world()
            .get::<Children>(stack)
            .unwrap()
            .iter()
            .find(|child| {
                app.world().entity(*child).contains::<Browser>()
                    && app
                        .world()
                        .get::<PageMetadata>(*child)
                        .is_some_and(|metadata| metadata.url == url)
            })
            .unwrap()
    };

    let first = open(&mut app, "vmux://sessions/");
    app.world_mut().entity_mut(first).insert((
        PageReady {},
        SurfacePaintReady,
        SurfacePresentationReady,
        PageIdentity::from("old session"),
    ));
    app.update();
    app.update();
    let second = open(&mut app, "vmux://sessions/codex/session-1");

    let browsers = app
        .world()
        .get::<Children>(stack)
        .unwrap()
        .iter()
        .filter(|child| app.world().entity(*child).contains::<Browser>())
        .collect::<Vec<_>>();
    assert_eq!(browsers.len(), 1);
    assert_eq!(first, second);
    assert_eq!(
        app.world().get::<PageMetadata>(browsers[0]).unwrap().url,
        "vmux://sessions/codex/session-1"
    );
    assert!(app.world().get::<PageIdentity>(second).is_none());
}

#[test]
fn hosted_page_group_reuses_one_surface_across_parent_and_child_routes() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, PagePlugin, HostedPagePlugin));
    for (url, title, icon, subtree) in [
        ("vmux://vm/", "VM", BuiltinIcon::Computer, false),
        ("vmux://vm/docker", "Docker", BuiltinIcon::Docker, false),
        (
            "vmux://vm/docker/containers",
            "Containers",
            BuiltinIcon::Containers,
            true,
        ),
    ] {
        app.world_mut().spawn((
            HostedPage {
                url,
                title,
                owns_subtree: subtree,
            },
            PageManifest {
                route: url,
                url,
                asset_host: "vm",
                owns_subtree: subtree,
                title,
                title_message_id: None,
                replaces_command: None,
                keywords: &[],
                icon: Some(icon),
                command_bar: false,
                startup: false,
                reports_title: false,
                placement: PagePlacement {
                    group: "vm",
                    reuse: PageReuse::Group,
                    ..Default::default()
                },
            },
        ));
    }
    let stack = app.world_mut().spawn(Stack::default()).id();
    let mut first = None;
    for url in [
        "vmux://vm/",
        "vmux://vm/docker",
        "vmux://vm/docker/containers",
        "vmux://vm/docker/containers/groups/cloud/containers/account/info",
        "vmux://vm/docker",
        "vmux://vm/",
    ] {
        let navigation = PageOpenId::new();
        app.world_mut()
            .entity_mut(stack)
            .insert(PageNavigation::new(navigation));
        app.world_mut().spawn(PageOpenTask {
            id: navigation,
            stack,
            url: url.into(),
            request_id: None,
        });
        app.update();
        let surfaces = app
            .world()
            .get::<Children>(stack)
            .unwrap()
            .iter()
            .filter(|child| app.world().get::<Browser>(*child).is_some())
            .collect::<Vec<_>>();
        assert_eq!(
            surfaces.len(),
            1,
            "navigation recreated a VM surface for {url}"
        );
        let surface = surfaces[0];
        assert_eq!(*first.get_or_insert(surface), surface);
        assert_eq!(app.world().get::<PageMetadata>(surface).unwrap().url, url);
        app.world_mut().entity_mut(surface).insert((
            PageReady {},
            SurfacePaintReady,
            SurfacePresentationReady,
        ));
        app.update();
        app.update();
    }
}

#[test]
fn hosted_navigation_retargets_a_pending_rendering_surface() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, PagePlugin, HostedPagePlugin))
        .add_message::<PageOpenRequest>();
    app.world_mut().spawn(HostedPage::subtree("git://", "Git"));
    let stack = app.world_mut().spawn(Stack::bundle()).id();
    for url in ["git://repository/main", "git://repository/vmx-226"] {
        let navigation = PageOpenId::new();
        app.world_mut()
            .entity_mut(stack)
            .insert(PageNavigation::new(navigation));
        app.world_mut().spawn(PageOpenTask {
            id: navigation,
            stack,
            url: url.to_string(),
            request_id: None,
        });
        app.update();
    }

    let browsers = app
        .world()
        .get::<Children>(stack)
        .unwrap()
        .iter()
        .filter(|child| app.world().entity(*child).contains::<Browser>())
        .collect::<Vec<_>>();
    assert_eq!(browsers.len(), 1);
    let browser = browsers[0];
    assert_eq!(
        app.world().get::<PageMetadata>(browser).unwrap().url,
        "git://repository/vmx-226"
    );
    let navigation = app.world().get::<PageNavigation>(stack).unwrap();
    assert!(
        app.world()
            .get::<SurfaceHandoff>(browser)
            .is_some_and(|handoff| super::super::SurfaceHandoffOps(handoff).matches(navigation))
    );
}

#[test]
fn latest_same_frame_hosted_open_is_the_only_task_claimed() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, HostedPagePlugin));
    app.world_mut().spawn(HostedPage::subtree("git://", "Git"));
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
fn navigation_between_page_families_replaces_the_rendering_surface() {
    let mut app = App::new();
    app.add_plugins((MinimalPlugins, PagePlugin, HostedPagePlugin))
        .add_message::<PageOpenRequest>();
    app.world_mut()
        .spawn(HostedPage::subtree("vmux://sessions/", "Sessions"));
    app.world_mut()
        .spawn(HostedPage::subtree("vmux://projects/", "Projects"));
    let stack = app.world_mut().spawn(Stack::default()).id();

    let open = |app: &mut App, url: &str| {
        let navigation = PageOpenId::new();
        app.world_mut()
            .entity_mut(stack)
            .insert(PageNavigation::new(navigation));
        app.world_mut().spawn(PageOpenTask {
            id: navigation,
            stack,
            url: url.to_string(),
            request_id: None,
        });
        app.update();
        app.update();
        app.world()
            .get::<Children>(stack)
            .unwrap()
            .iter()
            .find(|child| {
                app.world().entity(*child).contains::<Browser>()
                    && app
                        .world()
                        .get::<PageMetadata>(*child)
                        .is_some_and(|metadata| metadata.url == url)
            })
            .unwrap()
    };

    let sessions = open(&mut app, "vmux://sessions/");
    app.world_mut().entity_mut(sessions).insert((
        PageReady {},
        SurfacePaintReady,
        SurfacePresentationReady,
    ));
    app.update();
    app.update();
    let projects = open(&mut app, "vmux://projects/");

    assert!(app.world().get_entity(sessions).is_ok());
    assert!(app.world().get::<SurfaceHandoff>(projects).is_some());
    app.world_mut()
        .entity_mut(projects)
        .insert((PageReady {}, PendingWebviewReveal::pending()));
    app.update();

    assert!(app.world().get_entity(sessions).is_ok());
    assert!(app.world().get::<SurfaceHandoff>(projects).is_some());

    app.world_mut()
        .entity_mut(projects)
        .insert(SurfacePaintReady);
    app.update();

    assert!(app.world().get_entity(sessions).is_ok());
    assert!(app.world().get::<SurfaceHandoff>(projects).is_some());

    app.world_mut()
        .entity_mut(projects)
        .insert(SurfacePresentationReady);
    app.update();
    app.update();

    assert_ne!(sessions, projects);
    assert!(
        app.world()
            .get::<SurfacePresentationReady>(projects)
            .is_some()
    );
    assert_eq!(
        app.world()
            .get::<Children>(stack)
            .unwrap()
            .iter()
            .filter(|child| app.world().entity(*child).contains::<Browser>())
            .count(),
        1
    );
}
